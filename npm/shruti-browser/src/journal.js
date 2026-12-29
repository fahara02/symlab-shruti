// The device journal: a dictation's sound kept on the device, sealed under the signed-in
// person's key, until the hub says each part is finished. Bounded by bytes and by age; every row
// it drops is reported, never kept forever and never dropped silently.
//
// Rows are written in chunks (about a second each, and at every cut), so a browser crash loses at
// most one chunk of sound. Each chunk is sealed with AES-GCM; its owner, dictation, part and
// offset are bound into the seal, so a row cannot be moved to another place or person.

const encoder = new TextEncoder();

/** Rows kept in memory: for tests, and for hosts that keep nothing across reloads. */
export class MemoryStore {
  constructor() {
    this.rows = new Map();
  }
  async put(row) {
    this.rows.set(row.key, row);
  }
  async remove(keys) {
    for (const key of keys) this.rows.delete(key);
  }
  async get(key) {
    return this.rows.get(key);
  }
  async list() {
    return [...this.rows.values()];
  }
}

/** A row's key: sorts by owner, dictation, part, then offset. */
function rowKey(owner, dictationId, part, offset, kind) {
  const pad = (n) => String(n).padStart(12, "0");
  return `${owner}\u0000${dictationId}\u0000${pad(part)}\u0000${pad(offset)}\u0000${kind}`;
}

function bound(row) {
  return encoder.encode(`${row.owner}\u0000${row.dictationId}\u0000${row.part}\u0000${row.offset}\u0000${row.kind}`);
}

export class JournalError extends Error {
  constructor(code, message) {
    super(message);
    this.name = "JournalError";
    this.code = code;
  }
}

/**
 * The journal of one signed-in owner. `limits`: { owner, key: () => Promise<CryptoKey>,
 * bytesMax, ageMaxMs }. `onDropped(dropped)` hears of every row dropped.
 */
export class Journal {
  constructor(store, limits, { onDropped = () => {}, onWriteFailed = () => {}, now = () => Date.now(), chunkSamples = 16_000 } = {}) {
    if (typeof limits?.owner !== "string" || limits.owner === "") throw new JournalError("INVALID_OPTIONS", "journal.owner must be a non-empty string");
    if (typeof limits.key !== "function") throw new JournalError("INVALID_OPTIONS", "journal.key must be a function returning a CryptoKey");
    if (!(Number.isSafeInteger(limits.bytesMax) && limits.bytesMax >= 1_000_000)) throw new JournalError("INVALID_OPTIONS", "journal.bytesMax must be at least 1000000");
    if (!(Number.isSafeInteger(limits.ageMaxMs) && limits.ageMaxMs >= 60_000)) throw new JournalError("INVALID_OPTIONS", "journal.ageMaxMs must be at least 60000");
    this.store = store;
    this.owner = limits.owner;
    this.keyOf = limits.key;
    this.bytesMax = limits.bytesMax;
    this.ageMaxMs = limits.ageMaxMs;
    this.onDropped = onDropped;
    this.onWriteFailed = onWriteFailed;
    this.now = now;
    this.chunkSamples = chunkSamples;
    /** Unwritten sound by dictation and part: { partStart, offset, samples: Int16Array[] , length }. */
    this.open = new Map();
    this.key = null;
    this.queue = Promise.resolve();
    /** Every row's metadata (no sound), loaded once: no scan of the stored sound on a tick. */
    this.index = null;
  }

  /**
   * The metadata index, loaded from the store the first time. `fresh`: read again, for the rare
   * work that must see rows other workers wrote (a resend after another tab's crash, the kept
   * list, a purge); writes on every tick use the index as it is.
   */
  async meta(fresh = false) {
    if (this.index === null || fresh) {
      this.index = new Map();
      for (const row of await this.store.list()) this.index.set(row.key, strip(row));
    }
    return [...this.index.values()];
  }

  async putRow(row) {
    await this.meta();
    await this.store.put(row);
    this.index.set(row.key, strip(row));
  }

  async removeRows(keys) {
    await this.meta();
    await this.store.remove(keys);
    for (const key of keys) this.index.delete(key);
  }

  /** One write at a time, in order. */
  serial(work) {
    const run = this.queue.then(work).catch((error) => {
      // A write the browser refused (no room left, the store evicted): reported, never silent.
      this.onWriteFailed({ code: error?.name === "QuotaExceededError" ? "quota" : error?.code ?? "write", message: String(error?.message ?? error) });
      throw error;
    });
    this.queue = run.catch(() => {});
    return run;
  }

  async cryptoKey() {
    this.key ??= await this.keyOf();
    return this.key;
  }

  async seal(row, pcm) {
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const data = new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength);
    const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: bound(row) }, await this.cryptoKey(), data);
    // Raw ArrayBuffers, not Blobs or views: they persist the same in every browser.
    return { ...row, iv: iv.buffer, sealed, bytes: sealed.byteLength + 12 };
  }

  async unseal(row) {
    if (row.owner !== this.owner) throw new JournalError("wrongOwner", "a row of another person");
    const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: row.iv, additionalData: bound(row) }, await this.cryptoKey(), row.sealed);
    return new Int16Array(plain);
  }

  /** Takes sound of a part; writes a chunk once a second's worth is waiting. */
  sound(dictationId, part, partStart, offset, pcm) {
    const id = `${dictationId}\u0000${part}`;
    let open = this.open.get(id);
    if (!open) {
      open = { dictationId, part, partStart, offset, chunks: [], length: 0 };
      this.open.set(id, open);
    }
    open.chunks.push(pcm.slice());
    open.length += pcm.length;
    if (open.length >= this.chunkSamples) return this.flush(id);
    return Promise.resolve();
  }

  flush(id) {
    const write = this.take(id);
    return write ? this.serial(write) : Promise.resolve();
  }

  /** Writes every waiting chunk of a dictation now (before a replay). */
  async flushAll(dictationId) {
    const ids = [...this.open.keys()].filter((id) => this.open.get(id).dictationId === dictationId);
    await Promise.all(ids.map((id) => this.flush(id)));
    await this.queue;
  }

  /** Takes a part's waiting sound out of memory; the write that keeps it, or none. */
  take(id) {
    const open = this.open.get(id);
    if (!open || open.length === 0) return null;
    this.open.set(id, { ...open, offset: open.offset + open.length, chunks: [], length: 0 });
    const pcm = new Int16Array(open.length);
    let at = 0;
    for (const chunk of open.chunks) {
      pcm.set(chunk, at);
      at += chunk.length;
    }
    return async () => {
      const row = { owner: this.owner, dictationId: open.dictationId, part: open.part, partStart: open.partStart, offset: open.offset, kind: "sound", atMs: this.now() };
      row.key = rowKey(row.owner, row.dictationId, row.part, row.offset, row.kind);
      await this.make_room(pcm.byteLength + 28, open.dictationId);
      await this.putRow(await this.seal(row, pcm));
    };
  }

  /**
   * The part is complete: its last sound and its cut are written in ONE step of the journal, so
   * nothing (the hub saying the part is finished, say) can come between them and leave the cut
   * behind. Resolves once both are kept.
   */
  cut(dictationId, part, partStart, length, voiced, mark = {}) {
    const id = `${dictationId}\u0000${part}`;
    const sound = this.take(id);
    this.open.delete(id);
    return this.serial(async () => {
      if (sound) await sound();
      const row = { owner: this.owner, dictationId, part, partStart, offset: length, kind: "cut", voiced, mark, atMs: this.now(), bytes: 64 };
      row.key = rowKey(row.owner, dictationId, part, length, "cut");
      await this.putRow(row);
    });
  }


  /** The hub finished these parts (phrase, notHeard, discarded, missing): their rows go. */
  finished(dictationId, parts) {
    const wanted = new Set(parts);
    return this.serial(async () => {
      const rows = (await this.meta()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && wanted.has(r.part));
      await this.removeRows(rows.map((r) => r.key));
    });
  }

  /**
   * What to send again from `part`, `offset` on: in order, `{ kind: "sound", part, partStart,
   * offset, pcm }` and `{ kind: "cut", part, partStart, length, voiced }`.
   */
  async from(dictationId, part, offset) {
    await this.queue;
    const rows = (await this.meta(true))
      .filter((r) => r.owner === this.owner && r.dictationId === dictationId && (r.part > part || (r.part === part && (r.kind === "cut" || r.offset >= offset))))
      .sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
    const out = [];
    for (const row of rows) {
      if (row.kind === "cut") out.push({ kind: "cut", part: row.part, partStart: row.partStart, length: row.offset, voiced: row.voiced, mark: row.mark ?? {} });
      else out.push({ kind: "sound", part: row.part, partStart: row.partStart, offset: row.offset, pcm: await this.unseal(await this.store.get(row.key)) });
    }
    return out;
  }

  /** Dictations with kept rows, for an owner (default this one). */
  async kept(owner = this.owner) {
    await this.queue;
    const by = new Map();
    for (const row of await this.meta(true)) {
      if (row.owner !== owner) continue;
      const k = by.get(row.dictationId) ?? { dictationId: row.dictationId, parts: new Set(), bytes: 0, oldestAtMs: row.atMs };
      k.parts.add(row.part);
      k.bytes += row.bytes ?? 0;
      k.oldestAtMs = Math.min(k.oldestAtMs, row.atMs);
      by.set(row.dictationId, k);
    }
    return [...by.values()].map((k) => ({ ...k, parts: k.parts.size }));
  }

  /** Drops one dictation's rows (this owner's only) with a report. */
  purge(dictationId, reason = "purged") {
    return this.serial(() => this.drop((r) => r.owner === this.owner && r.dictationId === dictationId, reason)).then((list) => list[0] ?? { dictationId, reason, parts: 0, bytes: 0 });
  }

  /** Drops every row of the signed-in owner (sign-out). Another owner's rows are refused. */
  purgeOwner(owner) {
    if (owner !== this.owner) return Promise.reject(new JournalError("wrongOwner", "only the signed-in person's rows can be purged"));
    return this.serial(() => this.drop((r) => r.owner === owner, "ownerPurged"));
  }

  /** Drops rows past their age, of every owner: nothing is kept forever. */
  expire() {
    const oldest = this.now() - this.ageMaxMs;
    return this.serial(() => this.drop((r) => r.atMs < oldest, "age"));
  }

  /**
   * Before writing `bytes`: drops this owner's whole dictations, oldest first, until they fit
   * (never the open one, never another person's). If they still do not fit, the write is refused.
   */
  async make_room(bytes, writing) {
    const rows = await this.meta();
    let total = rows.reduce((sum, r) => sum + (r.bytes ?? 0), 0);
    if (total + bytes <= this.bytesMax) return;
    const ages = new Map();
    for (const r of rows) {
      if (r.owner !== this.owner || r.dictationId === writing) continue;
      ages.set(r.dictationId, Math.min(ages.get(r.dictationId) ?? Infinity, r.atMs));
    }
    for (const [dictationId] of [...ages].sort((a, b) => a[1] - b[1])) {
      if (total + bytes <= this.bytesMax) return;
      const [dropped] = await this.drop((r) => r.owner === this.owner && r.dictationId === dictationId, "room");
      total -= dropped?.bytes ?? 0;
    }
    if (total + bytes > this.bytesMax) throw new JournalError("room", "no room left in the device journal for this person");
  }

  /**
   * A dictation ended (`gone`) before the hub had all its sound: its rows move to the dictation the
   * host made in its place, sealed again (the seal binds the dictation), with the same parts.
   */
  rehome(fromId, toId) {
    return this.serial(async () => {
      const rows = (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === fromId);
      // The new dictation starts at part 0 and sample 0: the kept parts are numbered from there.
      const firstPart = Math.min(...rows.map((r) => r.part));
      const firstStart = Math.min(...rows.map((r) => r.partStart));
      for (const meta of rows) {
        const stored = await this.store.get(meta.key);
        const moved = { ...meta, dictationId: toId, part: meta.part - firstPart, partStart: meta.partStart - firstStart };
        moved.key = rowKey(moved.owner, toId, moved.part, moved.offset, moved.kind);
        if (meta.kind === "sound") await this.putRow(await this.seal(moved, await this.unseal(stored)));
        else await this.putRow({ ...stored, dictationId: toId, part: moved.part, partStart: moved.partStart, key: moved.key });
      }
      await this.removeRows(rows.map((r) => r.key));
      return rows.length === 0 ? { rows: 0, partShift: 0, startShift: 0 } : { rows: rows.length, partShift: firstPart, startShift: firstStart };
    });
  }

  /** Removes the rows that match; reports one Dropped per dictation. */
  async drop(match, reason) {
    const rows = (await this.meta(true)).filter(match);
    if (rows.length === 0) return [];
    await this.removeRows(rows.map((r) => r.key));
    const by = new Map();
    for (const r of rows) {
      const d = by.get(r.dictationId) ?? { dictationId: r.dictationId, reason, parts: new Set(), bytes: 0 };
      d.parts.add(r.part);
      d.bytes += r.bytes ?? 0;
      by.set(r.dictationId, d);
    }
    const list = [...by.values()].map((d) => ({ ...d, parts: d.parts.size }));
    for (const dropped of list) this.onDropped(dropped);
    return list;
  }
}

/** A row without its sound, for the index. */
function strip(row) {
  const { sealed, iv, ...meta } = row;
  return meta;
}

/** The parts an event of the hub says are finished, so their kept sound may go. */
export function finishedParts(event) {
  switch (event?.kind) {
    case "phrase":
      return [event.phrase.part];
    case "notHeard":
      return [event.notHeard.part];
    case "discarded":
      return [event.part];
    case "missing": {
      const { part, last } = event.missing;
      const parts = [];
      for (let p = part; p <= last && parts.length < 10_000; p++) parts.push(p);
      return parts;
    }
    default:
      return [];
  }
}
