// Sanchay, the device journal: a dictation's sound kept on the device, sealed, until the hub says
// each part is finished. Bounded by bytes and by age; every row it drops is reported, never kept
// forever and never dropped silently.
//
// Rows are written in chunks (about a second each, and at every cut), so a browser crash loses at
// most one chunk of sound. Each chunk is sealed with AES-GCM under its recording's own key, with a
// fresh random nonce per row; its owner, dictation, part, offset and key are bound into the seal,
// so a row cannot be moved to another place or person. Each recording key is kept wrapped by the
// person's wrapping key on this device: a non-extractable CryptoKey made at first use, bound to
// the person, never leaving the store (see `docs/host-api.md`, "The device journal").

import { packPackets, unpackPackets } from "./sankshep.js";

const encoder = new TextEncoder();

/** The row format written now; rows without `v` are of the first format (sealed by the host key). */
export const ROW_FORMAT = 2;
/** How long another worker's new recording key is kept though no row is sealed under it yet. */
const FOREIGN_KEY_GRACE_MS = 30_000;

/** Records kept in memory by their `key`, copied in and out as IndexedDB does. */
export class MemoryTable {
  constructor() {
    this.map = new Map();
  }
  async put(record) {
    this.map.set(record.key, structuredClone(record));
  }
  async remove(keys) {
    for (const key of keys) this.map.delete(key);
  }
  async get(key) {
    const record = this.map.get(key);
    return record === undefined ? undefined : structuredClone(record);
  }
  async list() {
    return [...this.map.values()].map((record) => structuredClone(record));
  }
}

/** Rows kept in memory: for tests, and for hosts that keep nothing across reloads. */
export class MemoryStore {
  constructor() {
    this.rows = new Map();
    this.tables = new Map();
  }
  /** Another table beside the rows: `keys` (recording keys), `wraps` (wrapping keys), `meta`. */
  table(name) {
    let table = this.tables.get(name);
    if (!table) this.tables.set(name, (table = new MemoryTable()));
    return table;
  }
  /** How many rows are sealed under this recording key. */
  async refs(keyId) {
    let count = 0;
    for (const row of this.rows.values()) if (row.keyId === keyId) count += 1;
    return count;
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

/** What a row's seal binds: its place and owner (and, from format 2, its recording key). */
function bound(row) {
  const place = `${row.owner}\u0000${row.dictationId}\u0000${row.part}\u0000${row.offset}\u0000${row.kind}`;
  return encoder.encode(row.v === ROW_FORMAT ? `${ROW_FORMAT}\u0000${place}\u0000${row.keyId}` : place);
}

/** What a recording key's wrap binds: the person, the recording and the key's id. */
function wrapBound(record) {
  return encoder.encode(`${record.owner}\u0000${record.dictationId}\u0000${record.key}`);
}

/** A fresh 96-bit nonce from the platform's random source: one per sealed row or wrap. */
function nonce() {
  return crypto.getRandomValues(new Uint8Array(12));
}

/** Parts, bytes and dictations of rows. */
function summary(rows) {
  const parts = new Set(rows.map((r) => `${r.dictationId}\u0000${r.part}`));
  return {
    dictations: new Set(rows.map((r) => r.dictationId)).size,
    parts: parts.size,
    bytes: rows.reduce((sum, r) => sum + (r.bytes ?? 0), 0),
  };
}

/** Runs of consecutive part numbers: `[{ part, last }]`. */
function runs(parts) {
  const sorted = [...new Set(parts)].sort((a, b) => a - b);
  const out = [];
  for (const part of sorted) {
    const run = out.at(-1);
    if (run && run.last + 1 === part) run.last = part;
    else out.push({ part, last: part });
  }
  return out;
}

export class JournalError extends Error {
  constructor(code, message, detail) {
    super(message);
    this.name = "JournalError";
    this.code = code;
    if (detail !== undefined) this.detail = detail;
  }
}

/**
 * The journal of one signed-in owner. `limits`: { owner, key?: () => Promise<CryptoKey>,
 * bytesMax?, ageMaxMs? } (each none when left out: nothing unconfirmed is ever dropped); `key` is the host's key of the first row format, only to read rows an
 * older version wrote. `onDropped(dropped)` hears of every row dropped; `onKeyLost(report)` of
 * every recording whose rows can no longer be opened, once; `onEvicted(report)` of rows the
 * browser removed, once (needs `marker`, a store apart from the journal's own).
 */
export class Journal {
  constructor(
    store,
    limits,
    {
      onDropped = () => {},
      onWriteFailed = () => {},
      onKeyLost = () => {},
      onEvicted = () => {},
      onWrote = () => {},
      onFreed = () => {},
      marker = null,
      now = () => Date.now(),
      chunkSamples = 16_000,
    } = {},
  ) {
    if (typeof limits?.owner !== "string" || limits.owner === "") throw new JournalError("INVALID_OPTIONS", "journal.owner must be a non-empty string");
    if (limits.key !== undefined && limits.key !== null && typeof limits.key !== "function") throw new JournalError("INVALID_OPTIONS", "journal.key must be a function returning a CryptoKey");
    // Left out (or null), a limit is none: the quota governs, and no unconfirmed row is ever
    // dropped for room or age. Given, it drops the oldest with a report, as before.
    if (limits.bytesMax != null && !(Number.isSafeInteger(limits.bytesMax) && limits.bytesMax >= 1_000_000)) throw new JournalError("INVALID_OPTIONS", "journal.bytesMax must be at least 1000000");
    if (limits.ageMaxMs != null && !(Number.isSafeInteger(limits.ageMaxMs) && limits.ageMaxMs >= 60_000)) throw new JournalError("INVALID_OPTIONS", "journal.ageMaxMs must be at least 60000");
    this.store = store;
    this.owner = limits.owner;
    this.legacyKeyOf = limits.key ?? null;
    this.legacyKey = undefined;
    this.bytesMax = limits.bytesMax ?? Infinity;
    this.ageMaxMs = limits.ageMaxMs ?? Infinity;
    this.onDropped = onDropped;
    this.onWriteFailed = onWriteFailed;
    this.onKeyLost = onKeyLost;
    this.onEvicted = onEvicted;
    this.onWrote = onWrote;
    this.onFreed = onFreed;
    this.marker = marker;
    /** Dictations this journal knows the marker names (eviction is told against it). */
    this.marked = new Set();
    // Recording keys and wrapping keys live beside the rows; a store without tables keeps them in
    // memory only (they, and so the rows, do not outlive the page).
    this.keys = store.table?.("keys") ?? new MemoryTable();
    this.wraps = store.table?.("wraps") ?? new MemoryTable();
    this.metaTable = store.table?.("meta") ?? null;
    /** Opened recording keys by id, and the key each dictation writes under. */
    this.recordingKeys = new Map();
    this.writing = new Map();
    /** This person's wrapping key for new recordings, once loaded or made. */
    this.wrap = null;
    this.now = now;
    /** This journal's own mark on the recording keys it makes (another worker may share the store). */
    this.instance = crypto.randomUUID();
    this.chunkSamples = chunkSamples;
    /** Unwritten sound by dictation and part: { partStart, offset, samples: Int16Array[] , length }. */
    this.open = new Map();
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
    const before = this.index.get(row.key)?.bytes ?? 0;
    await this.store.put(row);
    this.index.set(row.key, strip(row));
    if ((row.bytes ?? 0) > before) this.onWrote((row.bytes ?? 0) - before);
    // The marker names a dictation once its first row is kept, never before: it never names
    // one with no row unless the browser took the rows.
    if (this.marker && !this.marked.has(row.dictationId)) {
      await this.marker.put({ key: `${this.owner}\u0000${row.dictationId}`, kind: "dictation", owner: this.owner, dictationId: row.dictationId, atMs: this.now() });
      this.marked.add(row.dictationId);
    }
  }

  async removeRows(keys) {
    if (keys.length === 0) return;
    await this.meta();
    const removed = keys.map((key) => this.index.get(key)).filter(Boolean);
    const going = new Set(keys);
    const touched = new Set(removed.map((r) => `${r.owner}\u0000${r.dictationId}`));
    const emptied = [...touched].filter((id) => ![...this.index.values()].some((r) => !going.has(r.key) && `${r.owner}\u0000${r.dictationId}` === id));
    // The marker lets go of a dictation before its last row goes, so a crash between the two
    // never makes a dictation look evicted.
    if (this.marker && emptied.length > 0) {
      await this.marker.remove(emptied);
      for (const id of emptied) {
        const [owner, dictationId] = id.split("\u0000");
        if (owner === this.owner) this.marked.delete(dictationId);
      }
    }
    await this.store.remove(keys);
    for (const key of keys) this.index.delete(key);
    const freed = removed.reduce((sum, r) => sum + (r.bytes ?? 0), 0);
    if (freed > 0) this.onFreed(freed);
    for (const id of emptied) {
      const [owner, dictationId] = id.split("\u0000");
      if (owner === this.owner) await this.forgetRecordingKeys(dictationId);
    }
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

  // ---- keys ----------------------------------------------------------------------------

  /**
   * This person's wrapping key for new recordings: the newest one not retired, or a new one made
   * now (first use, or after `rotateKey`). Non-extractable: it can wrap and unwrap, never be read.
   */
  async currentWrap() {
    if (this.wrap) return this.wrap;
    const mine = (await this.wraps.list()).filter((w) => w.owner === this.owner && !w.retiredAtMs).sort((a, b) => b.createdAtMs - a.createdAtMs);
    if (mine[0]) return (this.wrap = mine[0]);
    const cryptoKey = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["wrapKey", "unwrapKey"]);
    const wrap = { key: crypto.randomUUID(), owner: this.owner, cryptoKey, createdAtMs: this.now() };
    await this.wraps.put(wrap);
    return (this.wrap = wrap);
  }

  /** Opens a recording key's record with its wrapping key; throws `keyLost` when it cannot. */
  async unwrapRecord(record) {
    if (record?.owner !== this.owner) throw new JournalError("keyLost", "no recording key of this person");
    const wrap = await this.wraps.get(record.wrapId);
    if (!wrap || wrap.owner !== this.owner) throw new JournalError("keyLost", "the wrapping key is gone");
    try {
      return await crypto.subtle.unwrapKey("raw", record.wrapped, wrap.cryptoKey, { name: "AES-GCM", iv: record.iv, additionalData: wrapBound(record) }, { name: "AES-GCM" }, false, ["encrypt", "decrypt"]);
    } catch {
      throw new JournalError("keyLost", "the recording key does not unwrap");
    }
  }

  /**
   * The key a dictation's new rows are sealed under: one per recording, made at its first row
   * under the current wrapping key, and kept (wrapped) until its last row is gone.
   */
  async writingKey(dictationId) {
    const known = this.writing.get(dictationId);
    if (known && this.recordingKeys.has(known)) return { keyId: known, key: this.recordingKeys.get(known) };
    // Only a key this journal made: another worker's (one per tab where there is no
    // SharedWorker) may be let go by that worker whenever its own rows of it are gone.
    const records = (await this.keys.list()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.madeBy === this.instance).sort((a, b) => b.createdAtMs - a.createdAtMs);
    for (const record of records) {
      const key = await this.unwrapRecord(record).catch(() => null);
      if (key) {
        this.recordingKeys.set(record.key, key);
        this.writing.set(dictationId, record.key);
        return { keyId: record.key, key };
      }
    }
    const wrap = await this.currentWrap();
    const fresh = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, true, ["encrypt", "decrypt"]);
    const iv = nonce();
    const record = { key: crypto.randomUUID(), owner: this.owner, dictationId, wrapId: wrap.key, iv: iv.buffer, createdAtMs: this.now(), madeBy: this.instance };
    record.wrapped = await crypto.subtle.wrapKey("raw", fresh, wrap.cryptoKey, { name: "AES-GCM", iv, additionalData: wrapBound(record) });
    await this.keys.put(record);
    // Used from here on as unwrapped again: not extractable, as after a reload.
    const key = await this.unwrapRecord(record);
    this.recordingKeys.set(record.key, key);
    this.writing.set(dictationId, record.key);
    return { keyId: record.key, key };
  }

  /** The key a stored row opens with; throws `keyLost` when it is gone. */
  async readingKey(row) {
    if (row.v === ROW_FORMAT) {
      const open = this.recordingKeys.get(row.keyId);
      if (open) return open;
      const key = await this.unwrapRecord(await this.keys.get(row.keyId));
      this.recordingKeys.set(row.keyId, key);
      return key;
    }
    // A row of the first format: sealed under the host's key, read with it only.
    if (!this.legacyKeyOf) throw new JournalError("keyLost", "a row of an older version and no host key to open it");
    try {
      this.legacyKey ??= await this.legacyKeyOf();
    } catch {
      throw new JournalError("keyLost", "the host key of an older version is not given");
    }
    if (!this.legacyKey) throw new JournalError("keyLost", "the host key of an older version is not given");
    return this.legacyKey;
  }

  /**
   * A dictation's last row went: its recording keys go (unless sound of it still waits in
   * memory), and a retired wrapping key no recording key uses any more goes too.
   */
  async forgetRecordingKeys(dictationId) {
    if ([...this.open.values()].some((open) => open.dictationId === dictationId)) return;
    // Another worker's key made a moment ago may have no row yet: its first is being sealed.
    const records = (await this.keys.list()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && !(r.madeBy !== this.instance && this.now() - r.createdAtMs < FOREIGN_KEY_GRACE_MS));
    const unused = [];
    for (const record of records) if ((await this.refs(record.key)) === 0) unused.push(record.key);
    if (unused.length === 0) return;
    await this.keys.remove(unused);
    for (const keyId of unused) this.recordingKeys.delete(keyId);
    if (unused.includes(this.writing.get(dictationId))) this.writing.delete(dictationId);
    await this.forgetRetiredWraps();
  }

  /** Rows under a recording key, in the store (every worker's), or in the index. */
  async refs(keyId) {
    if (typeof this.store.refs === "function") return this.store.refs(keyId);
    return [...this.index.values()].filter((r) => r.keyId === keyId).length;
  }

  async forgetRetiredWraps() {
    const records = await this.keys.list();
    const retired = (await this.wraps.list()).filter((w) => w.owner === this.owner && w.retiredAtMs && !records.some((r) => r.wrapId === w.key));
    if (retired.length > 0) await this.wraps.remove(retired.map((w) => w.key));
  }

  /**
   * New recordings use a new wrapping key from now on. Rows sealed before stay readable under
   * the old one until they are sent and go; nothing is sealed again.
   */
  rotateKey() {
    return this.serial(async () => {
      const active = (await this.wraps.list()).filter((w) => w.owner === this.owner && !w.retiredAtMs);
      for (const wrap of active) await this.wraps.put({ ...wrap, retiredAtMs: this.now() });
      this.wrap = null;
      await this.currentWrap();
      await this.forgetRetiredWraps();
      return { rotatedAtMs: this.now() };
    });
  }

  /**
   * The person signs out on this device. Their wrapping keys go only once nothing of theirs is
   * left unsent; otherwise refused as `unsentKept` with what is kept. `discard`: their rows go
   * now (reported as `discarded`), and then their keys.
   */
  async signOut({ discard = false } = {}) {
    if (discard) for (const id of [...this.open.keys()]) this.open.delete(id);
    else await Promise.all([...this.open.keys()].map((id) => this.flush(id).catch(() => {})));
    return this.locked(async () => {
      const mine = (await this.meta(true)).filter((r) => r.owner === this.owner && r.kind !== "lost");
      if (mine.length > 0 && !discard) {
        const kept = summary(mine);
        throw new JournalError("unsentKept", `${kept.parts} parts of ${kept.dictations} recordings are not sent yet`, kept);
      }
      const dropped = discard ? await this.drop((r) => r.owner === this.owner, "discarded") : [];
      const records = (await this.keys.list()).filter((r) => r.owner === this.owner);
      await this.keys.remove(records.map((r) => r.key));
      const wraps = (await this.wraps.list()).filter((w) => w.owner === this.owner);
      await this.wraps.remove(wraps.map((w) => w.key));
      this.recordingKeys.clear();
      this.writing.clear();
      this.wrap = null;
      return { dropped };
    });
  }

  async seal(row, pcm) {
    const { keyId, key } = await this.writingKey(row.dictationId);
    const iv = nonce();
    const data = new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength);
    const sealedRow = { ...row, v: ROW_FORMAT, keyId };
    const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: bound(sealedRow) }, key, data);
    // Raw ArrayBuffers, not Blobs or views: they persist the same in every browser.
    return { ...sealedRow, iv: iv.buffer, sealed, bytes: sealed.byteLength + 12 };
  }

  /** The samples of a stored row. `wrongOwner`, `keyLost` (no key opens it) or `unreadable`. */
  async unseal(row) {
    return new Int16Array((await this.unsealBytes(row)).buffer);
  }

  /** The bytes of a stored row (a `sankshep` row's packets, packed); errors as `unseal`. */
  async unsealBytes(row) {
    if (row.owner !== this.owner) throw new JournalError("wrongOwner", "a row of another person");
    const key = await this.readingKey(row);
    try {
      return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: row.iv, additionalData: bound(row) }, key, row.sealed));
    } catch {
      throw new JournalError("unreadable", "the row does not open with its key");
    }
  }

  // ---- opening: eviction and lost keys --------------------------------------------------

  /**
   * At start: tells rows the browser evicted (against the marker) and recordings whose key is
   * lost, each once. Resolves with `{ evicted, keyLost }` (either may be null or empty).
   */
  openJournal() {
    return this.serial(async () => {
      let fresh = false;
      if (this.metaTable) {
        const known = await this.metaTable.get("db");
        if (!known) {
          fresh = true;
          await this.metaTable.put({ key: "db", dbId: crypto.randomUUID(), atMs: this.now() });
        }
      }
      const evicted = await this.findEvicted(fresh);
      const keyLost = await this.findLostKeys();
      return { evicted, keyLost };
    });
  }

  /** Dictations the marker names with no row left: the browser took them. Told once. */
  async findEvicted(fresh) {
    if (!this.marker) return null;
    const named = (await this.marker.list()).filter((m) => m.kind === "dictation" && m.owner === this.owner);
    const have = new Set((await this.meta(true)).filter((r) => r.owner === this.owner).map((r) => r.dictationId));
    const gone = named.filter((m) => !have.has(m.dictationId));
    for (const m of named) if (have.has(m.dictationId)) this.marked.add(m.dictationId);
    if (gone.length === 0) return null;
    await this.marker.remove(gone.map((m) => m.key));
    const report = { whole: fresh, dictations: gone.map((m) => ({ dictationId: m.dictationId, sinceMs: m.atMs })) };
    this.onEvicted(report);
    return report;
  }

  /**
   * Recordings of this person with rows no key opens (a wrapping or recording key gone, an
   * unwrap that fails, rows of an older version with no host key): each is reported and its
   * unreadable parts go, a report for the hub kept in their place. Reports the app was not told
   * of yet (a crash before) are told now.
   */
  async findLostKeys() {
    const rows = (await this.meta(true)).filter((r) => r.owner === this.owner && r.kind === "sound");
    const groups = new Map();
    for (const row of rows) {
      const id = row.v === ROW_FORMAT ? row.keyId : "\u0000legacy";
      groups.set(id, [...(groups.get(id) ?? []), row]);
    }
    const unreadable = [];
    for (const [, group] of groups) {
      try {
        // One row opened is the key checked: a key that unwraps opens every row sealed under it.
        const stored = await this.store.get(group[0].key);
        if (stored) await this.unseal(stored);
      } catch (error) {
        if (error?.code === "keyLost" || error?.code === "unreadable") unreadable.push(...group);
        else throw error;
      }
    }
    const reports = [];
    const byDictation = new Map();
    for (const row of unreadable) byDictation.set(row.dictationId, [...(byDictation.get(row.dictationId) ?? []), row]);
    for (const [dictationId, lost] of byDictation) reports.push(await this.loseRows(dictationId, lost, "keyLost"));
    // Told now if a crash came between the report row and the telling.
    const untold = (await this.meta()).filter((r) => r.owner === this.owner && r.kind === "lost" && !r.told);
    const byUntold = new Map();
    for (const row of untold) byUntold.set(row.dictationId, [...(byUntold.get(row.dictationId) ?? []), row]);
    for (const [dictationId, lost] of byUntold) reports.push(await this.tell(dictationId, lost));
    return reports;
  }

  /**
   * Rows that cannot be opened: their parts' rows go (sound, cut, discard), after a report row
   * per run of parts is kept for the hub (`lostReports`, sent as `lostOnDevice`). The app hears
   * of them once (`onKeyLost`). Called inside a step of the journal.
   */
  async loseRows(dictationId, unreadable, why) {
    const parts = new Set(unreadable.map((r) => r.part));
    const all = (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === dictationId && parts.has(r.part) && r.kind !== "lost");
    const written = [];
    for (const run of runs(parts)) {
      const inRun = all.filter((r) => r.part >= run.part && r.part <= run.last);
      const key = rowKey(this.owner, dictationId, run.part, 0, "lost");
      const before = this.index.get(key);
      const row = {
        key, owner: this.owner, dictationId, part: run.part, last: Math.max(run.last, before?.last ?? run.last), partStart: Math.min(...inRun.map((r) => r.partStart)),
        offset: 0, kind: "lost", why, lostParts: run.last - run.part + 1 + (before?.lostParts ?? 0), lostBytes: inRun.reduce((sum, r) => sum + (r.bytes ?? 0), 0) + (before?.lostBytes ?? 0),
        told: false, atMs: this.now(), bytes: 64,
      };
      await this.putRow(row);
      written.push(row);
    }
    await this.removeRows(all.map((r) => r.key));
    return this.tell(dictationId, written);
  }

  /** Tells the app of a dictation's lost parts, once: the report rows remember it was told. */
  async tell(dictationId, lost) {
    const report = { dictationId, parts: lost.reduce((n, r) => n + r.lostParts, 0), bytes: lost.reduce((n, r) => n + r.lostBytes, 0), why: lost[0]?.why ?? "keyLost" };
    this.onKeyLost(report);
    for (const row of lost) await this.putRow({ ...row, told: true });
    return report;
  }

  /** The reports of lost parts of a dictation not yet taken by the hub: `[{ key, part, last, why, bytes }]`. */
  async lostReports(dictationId) {
    const rows = (await this.locked(() => this.meta(true))).filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.kind === "lost");
    return rows.map((r) => ({ key: r.key, part: r.part, last: r.last, why: r.why, bytes: r.lostBytes }));
  }

  /** The hub took a report of lost parts: it goes. */
  lostSent(dictationId, key) {
    return this.serial(async () => {
      const row = this.index?.get(key) ?? (await this.store.get(key));
      if (row && row.kind === "lost" && row.owner === this.owner && row.dictationId === dictationId) await this.removeRows([key]);
    });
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
   * A Sankshep part's packets (`{ samples, preSkip, packets }`), kept sealed in one row beside its
   * PCM rows: a replay sends the one or the other, never both (see sankshep.js).
   */
  sankshep(dictationId, part, partStart, encoded) {
    return this.serial(async () => {
      if (this.isDone(dictationId, part)) return;
      const row = { owner: this.owner, dictationId, part, partStart, offset: 0, kind: "sankshep", codec: "opus", samples: encoded.samples, preSkip: encoded.preSkip, atMs: this.now() };
      row.key = rowKey(row.owner, dictationId, part, 0, "sankshep");
      const bytes = packPackets(encoded.packets);
      await this.make_room(bytes.byteLength + 28, dictationId);
      await this.putRow(await this.seal(row, bytes));
    });
  }

  /**
   * A part dropped on the device (too short to hold words, or silent): its sound goes now, and a
   * row saying "discard", with the part's `length` in samples and `why`, stays until the hub says
   * the part is discarded, so the same discard is sent again after a drop. `segment`, when the
   * part starts a capture segment: why the one before ended, sent again the same.
   */
  discard(dictationId, part, partStart, length, why, segment = null) {
    this.open.delete(`${dictationId}\u0000${part}`);
    return this.serial(async () => {
      const rows = (await this.meta()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.part === part && r.kind !== "lost");
      await this.removeRows(rows.map((r) => r.key));
      if (this.isDone(dictationId, part)) return;
      const row = { owner: this.owner, dictationId, part, partStart, offset: 0, kind: "discard", atMs: this.now(), bytes: 64 };
      if (Number.isSafeInteger(length)) row.length = length;
      if (typeof why === "string") row.why = why;
      if (segment) row.segment = segment;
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
      // A report of lost parts stays until the hub took it, even once the hub says them missing.
      const rows = (await this.meta()).filter((r) => r.owner === this.owner && r.dictationId === dictationId && wanted.has(r.part) && r.kind !== "lost");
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
      const rows = (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === dictationId && done.has(r.part) && r.kind !== "lost");
      await this.removeRows(rows.map((r) => r.key));
      return rows.length;
    });
  }

  /**
   * What to send again from `part`, `offset` on: in order, `{ kind: "sound", part, partStart,
   * offset, pcm }`, `{ kind: "cut", part, partStart, length, voiced }` and `{ kind: "discard",
   * part, partStart, length, why }` (`length` and `why` absent on a row an older version kept). Parts the hub finished are left out.
   */
  async from(dictationId, part, offset) {
    const rows = (await this.locked(() => this.meta(true)))
      .filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.kind !== "lost" && !this.isDone(dictationId, r.part) && (r.part > part || (r.part === part && (r.kind !== "sound" || r.offset >= offset))))
      .sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
    const samples = new Map();
    const unreadable = [];
    for (const row of rows) {
      if (row.kind !== "sound" && row.kind !== "sankshep") continue;
      // Released meanwhile (the hub finished its part): nothing to send again.
      const stored = await this.store.get(row.key);
      if (!stored) continue;
      try {
        samples.set(row.key, row.kind === "sound" ? await this.unseal(stored) : await this.unsealBytes(stored));
      } catch (error) {
        if (error?.code !== "keyLost" && error?.code !== "unreadable") throw error;
        unreadable.push(row);
      }
    }
    // Rows no key opens: reported once, and none of their parts is sent (not even a cut).
    if (unreadable.length > 0) await this.serial(() => this.loseRows(dictationId, unreadable, "keyLost"));
    const lost = new Set(unreadable.map((r) => r.part));
    const out = [];
    for (const row of rows) {
      if (lost.has(row.part)) continue;
      if (row.kind === "cut") out.push({ kind: "cut", part: row.part, partStart: row.partStart, length: row.offset, voiced: row.voiced, mark: row.mark ?? {} });
      else if (row.kind === "discard") out.push(discardRow(row));
      else if (row.kind === "sankshep" && samples.has(row.key)) {
        out.push({ kind: "sankshep", part: row.part, partStart: row.partStart, samples: row.samples, preSkip: row.preSkip, packets: unpackPackets(samples.get(row.key)) });
      } else if (row.kind === "sound" && samples.has(row.key)) out.push({ kind: "sound", part: row.part, partStart: row.partStart, offset: row.offset, pcm: samples.get(row.key) });
    }
    return out;
  }

  /**
   * Where a dictation stands by its kept rows alone (after a browser restart nothing in memory
   * knows): `parts`, the kept parts with a cut row; `open`, the parts with sound but neither a cut
   * nor a discard (their capture ended with the worker), each `{ part, partStart, length }` with
   * `length` the samples kept from offset 0 without a hole; `next`, `{ part, start }` just after
   * the last kept part. Parts the hub finished are left out.
   */
  async tail(dictationId) {
    const rows = (await this.locked(() => this.meta(true))).filter((r) => r.owner === this.owner && r.dictationId === dictationId && r.kind !== "lost" && !this.isDone(dictationId, r.part));
    const byPart = new Map();
    for (const row of rows) {
      if (!byPart.has(row.part)) byPart.set(row.part, []);
      byPart.get(row.part).push(row);
    }
    const parts = [];
    const open = [];
    const next = { part: 0, start: 0 };
    for (const [part, list] of [...byPart].sort((a, b) => a[0] - b[0])) {
      next.part = Math.max(next.part, part + 1);
      const cut = list.find((r) => r.kind === "cut");
      const discard = list.find((r) => r.kind === "discard");
      if (cut) {
        parts.push(part);
        next.start = Math.max(next.start, cut.partStart + cut.offset);
        continue;
      }
      if (discard) {
        if (Number.isSafeInteger(discard.length)) next.start = Math.max(next.start, discard.partStart + discard.length);
        continue;
      }
      let end = 0;
      for (const row of list.filter((r) => r.kind === "sound").sort((a, b) => a.offset - b.offset)) {
        if (row.offset > end) break;
        const stored = await this.store.get(row.key);
        if (!stored) break;
        let samples;
        try {
          samples = await this.unseal(stored);
        } catch {
          break; // a row no key opens: the replay reports it lost
        }
        end = Math.max(end, row.offset + samples.length);
      }
      if (end > 0) {
        open.push({ part, partStart: list[0].partStart, length: end });
        next.start = Math.max(next.start, list[0].partStart + end);
      }
    }
    return { parts, open, next };
  }

  /** Dictations with kept rows, for an owner (default this one). */
  async kept(owner = this.owner) {
    const by = new Map();
    for (const row of await this.locked(() => this.meta(true))) {
      if (row.owner !== owner || row.kind === "lost") continue;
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
      // Every kept sound row is opened first: one no key opens is reported and its parts go
      // (a report for the hub kept in their place, which moves like any row).
      const opened = new Map();
      const unreadable = [];
      for (const r of (await this.meta(true)).filter((r) => r.owner === this.owner && r.dictationId === fromId && (r.kind === "sound" || r.kind === "sankshep") && !this.isDone(fromId, r.part))) {
        const stored = await this.store.get(r.key);
        if (!stored) continue;
        try {
          opened.set(r.key, await this.unsealBytes(stored));
        } catch (error) {
          if (error?.code !== "keyLost" && error?.code !== "unreadable") throw error;
          unreadable.push(r);
        }
      }
      if (unreadable.length > 0) await this.loseRows(fromId, unreadable, "keyLost");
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
        if (meta.kind === "sound" || meta.kind === "sankshep") {
          if (opened.has(meta.key)) await this.putRow(await this.seal(moved, opened.get(meta.key)));
        } else {
          const mark = meta.kind === "cut" ? { ...(stored.mark ?? {}), rehomedFrom: stored.mark?.rehomedFrom ?? { dictationId: fromId, part: meta.part } } : stored.mark;
          const row = { ...stored, dictationId: toId, part: moved.part, partStart: moved.partStart, key: moved.key };
          if (mark !== undefined) row.mark = mark;
          if (meta.kind === "lost") row.last = stored.last - firstPart;
          await this.putRow(row);
        }
      }
      // The old dictation's emptied entries in memory go too (its waiting sound was written first),
      // before its rows, so its recording key goes with its last row.
      for (const [id, open] of this.open) if (open.dictationId === fromId && open.length === 0) this.open.delete(id);
      await this.removeRows([...rows, ...finished].map((r) => r.key));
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

/**
 * What to send again of a discard row: its part and start, and its length, why and segment when
 * kept.
 */
function discardRow(row) {
  const out = { kind: "discard", part: row.part, partStart: row.partStart };
  if (row.length !== undefined) out.length = row.length;
  if (row.why !== undefined) out.why = row.why;
  if (row.segment !== undefined) out.segment = row.segment;
  return out;
}
