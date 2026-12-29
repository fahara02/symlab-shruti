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
    /**
     * The parts the hub said are finished, by dictation (`finished`): their rows must not stay.
     * Only the hub's word goes in here; it is what a resync heals by (`heal`).
     */
    this.done = new Map();
  }

  /**
   * The metadata index, loaded from the store the first time. `fresh`: read again, for the rare
   * work that must see rows other workers wrote (a resend after another tab's crash, the kept
   * list, a purge); writes on every tick use the index as it is.
   *
   * Only ever called inside one step of the journal (`serial`, `locked`): every change to the
   * index is made in such a step, so a read again never races a write or a release. The new
   * index is built aside and put in place whole: no step ever sees it half-read.
   */
  async meta(fresh = false) {
    if (this.index === null || fresh) {
      const index = new Map();
      for (const row of await this.store.list()) index.set(row.key, strip(row));
      this.index = index;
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

  /** A read that must not interleave with the writes (it reads the index again): one step too. */
  locked(work) {
    const run = this.queue.then(work);
    this.queue = run.catch(() => {});
    return run;
  }

  /** True when the hub said this part of this dictation is finished. */
  isDone(dictationId, part) {
    return this.done.get(dictationId)?.has(part) ?? false;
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
      // The hub finished this part already (it had all its sound): nothing to keep.
      if (this.isDone(open.dictationId, open.part)) return;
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
      if (this.isDone(dictationId, part)) return;
      const row = { owner: this.owner, dictationId, part, partStart, offset: length, kind: "cut", voiced, mark, atMs: this.now(), bytes: 64 };
      row.key = rowKey(row.owner, dictationId, part, length, "cut");
      await this.putRow(row);
    });
  }

  /**
   * A part dropped as too short to hold words: its sound goes now, and a row saying "discard"
   * stays until the hub says the part is discarded, so the discard is sent again after a drop.
   */
  discard(dictationId, part, partStart) {
    this.open.delete(`${dictationId}\u0000${part}`);
    return this.serial(async () => {
      const rows = (await this.meta()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.part === part);
      await this.removeRows(rows.map((r) => r.key));
      if (this.isDone(dictationId, part)) return;
      const row = { owner: this.owner, dictationId, part, partStart, offset: 0, kind: "discard", atMs: this.now(), bytes: 64 };
      row.key = rowKey(row.owner, dictationId, part, 0, "discard");
      await this.putRow(row);
    });
  }

  /**
   * The hub finished these parts (phrase, notHeard, discarded, missing): their rows go, and so
   * does any sound of theirs still waiting in memory. The hub's word is remembered, so a row of
   * such a part that turns up later (`heal`) goes too, and none is written again.
   */
  finished(dictationId, parts) {
    const wanted = new Set(parts);
    let done = this.done.get(dictationId);
    if (!done) this.done.set(dictationId, (done = new Set()));
    for (const part of wanted) {
      done.add(part);
      this.open.delete(`${dictationId}\u0000${part}`);
    }
    return this.serial(async () => {
      const rows = (await this.meta()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && wanted.has(r.part));
      await this.removeRows(rows.map((r) => r.key));
    });
  }

  /**
   * A resync's check (after a reconnect, a re-home, a start): the rows of this dictation, read
   * again from the store, whose part the hub said is finished, go. Rows of a part the hub has
   * not finished stay, however old. Resolves with how many went.
   */
  heal(dictationId) {
    return this.serial(async () => {
      const done = this.done.get(dictationId);
      if (!done || done.size === 0) return 0;
      const rows = (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === dictationId && done.has(r.part));
      await this.removeRows(rows.map((r) => r.key));
      return rows.length;
    });
  }

  /**
   * What to send again from `part`, `offset` on: in order, `{ kind: "sound", part, partStart,
   * offset, pcm }`, `{ kind: "cut", part, partStart, length, voiced }` and `{ kind: "discard",
   * part, partStart }`. Parts the hub finished are left out.
   */
  async from(dictationId, part, offset) {
    const rows = (await this.locked(() => this.meta(true)))
      .filter((r) => r.owner === this.owner && r.dictationId === dictationId && !this.isDone(dictationId, r.part) && (r.part > part || (r.part === part && (r.kind !== "sound" || r.offset >= offset))))
      .sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
    const out = [];
    for (const row of rows) {
      if (row.kind === "cut") out.push({ kind: "cut", part: row.part, partStart: row.partStart, length: row.offset, voiced: row.voiced, mark: row.mark ?? {} });
      else if (row.kind === "discard") out.push({ kind: "discard", part: row.part, partStart: row.partStart });
      else {
        // Released meanwhile (the hub finished its part): nothing to send again.
        const stored = await this.store.get(row.key);
        if (stored) out.push({ kind: "sound", part: row.part, partStart: row.partStart, offset: row.offset, pcm: await this.unseal(stored) });
      }
    }
    return out;
  }

  /** Dictations with kept rows, for an owner (default this one). */
  async kept(owner = this.owner) {
    const by = new Map();
    for (const row of await this.locked(() => this.meta(true))) {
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
   * `floor`: `{ part, start }` of sound not kept yet (the open part, held sound), which moves by
   * the same shift, so the first part and sample of all of it become 0. Rows of a part the hub
   * finished do not move: they go.
   *
   * A moved cut row remembers where its part was first cut, in `mark.rehomedFrom`
   * (`{ dictationId, part }`), so its cut, sent again to the new dictation, says so and the host
   * can tell it from a part said anew. A second re-home keeps the first origin: every copy of a
   * part, in every dictation it went through, names the same place.
   */
  rehome(fromId, toId, floor = null) {
    return this.serial(async () => {
      const all = (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === fromId);
      const finished = all.filter((r) => this.isDone(fromId, r.part));
      const rows = all.filter((r) => !this.isDone(fromId, r.part));
      // The new dictation starts at part 0 and sample 0: the kept parts are numbered from there.
      const parts = rows.map((r) => r.part);
      const starts = rows.map((r) => r.partStart);
      if (Number.isSafeInteger(floor?.part)) parts.push(floor.part);
      if (Number.isSafeInteger(floor?.start)) starts.push(floor.start);
      const firstPart = parts.length === 0 ? 0 : Math.min(...parts);
      const firstStart = starts.length === 0 ? 0 : Math.min(...starts);
      for (const meta of rows) {
        const stored = await this.store.get(meta.key);
        const moved = { ...meta, dictationId: toId, part: meta.part - firstPart, partStart: meta.partStart - firstStart };
        moved.key = rowKey(moved.owner, toId, moved.part, moved.offset, moved.kind);
        if (meta.kind === "sound") await this.putRow(await this.seal(moved, await this.unseal(stored)));
        else {
          const mark = meta.kind === "cut" ? { ...(stored.mark ?? {}), rehomedFrom: stored.mark?.rehomedFrom ?? { dictationId: fromId, part: meta.part } } : stored.mark;
          const row = { ...stored, dictationId: toId, part: moved.part, partStart: moved.partStart, key: moved.key };
          if (mark !== undefined) row.mark = mark;
          await this.putRow(row);
        }
      }
      await this.removeRows([...rows, ...finished].map((r) => r.key));
      // The old dictation's emptied entries in memory go too (its waiting sound was written first).
      for (const [id, open] of this.open) if (open.dictationId === fromId && open.length === 0) this.open.delete(id);
      return { rows: rows.length, partShift: firstPart, startShift: firstStart };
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
