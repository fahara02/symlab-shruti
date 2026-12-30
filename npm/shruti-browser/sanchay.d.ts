// Types of @fhr-den/symlab-shruti-browser/sanchay: Sanchay, the device journal, on its own.
// The worker of the package uses it; a host may use it directly (tests, tools).
//
// Rows: `{ key, owner, dictationId, part, partStart, offset, kind, atMs, bytes }`, `kind` one of
// "sound" (sealed), "cut", "discard" and "lost" (a report of lost parts for the hub). A sound row
// of format 2 has `v: 2`, `keyId` (its recording key), `iv` (12 bytes, fresh per row) and
// `sealed` (AES-GCM, binding the row's format, owner, dictation, part, offset, kind and key id).
// A sound row without `v` is of the first format, sealed under the host key.

import type { Dropped, Evicted, KeyLost, QuotaStatus, UnsentKept } from "./index.js";

export type { Dropped, Evicted, KeyLost, QuotaStatus, UnsentKept };

/** The row format written now. */
export declare const ROW_FORMAT: 2;

/** Below this quota, with persistence refused, storage is taken as ephemeral. */
export declare const EPHEMERAL_QUOTA_BYTES: number;

/** A table of records keyed by `key`. */
export interface SanchayTable {
  put(record: { key: string } & Record<string, unknown>): Promise<void>;
  remove(keys: string[]): Promise<void>;
  get(key: string): Promise<any>;
  list(): Promise<any[]>;
}

/** Where rows live; `table` gives the stores beside them ("keys", "wraps", "meta"). */
export interface SanchayStore extends SanchayTable {
  table?(name: "keys" | "wraps" | "meta"): SanchayTable;
  /** Rows sealed under a recording key. */
  refs?(keyId: string): Promise<number>;
}

export declare class MemoryTable implements SanchayTable {
  put(record: { key: string }): Promise<void>;
  remove(keys: string[]): Promise<void>;
  get(key: string): Promise<any>;
  list(): Promise<any[]>;
}

/** Rows in memory (tests, hosts that keep nothing across reloads). */
export declare class MemoryStore implements SanchayStore {
  put(record: { key: string }): Promise<void>;
  remove(keys: string[]): Promise<void>;
  get(key: string): Promise<any>;
  list(): Promise<any[]>;
  table(name: "keys" | "wraps" | "meta"): MemoryTable;
  refs(keyId: string): Promise<number>;
}

/** Rows in IndexedDB (database version 2: rows, keys, wraps, meta). */
export declare class IdbStore implements SanchayStore {
  constructor(name?: string);
  readonly name: string;
  put(record: { key: string }): Promise<void>;
  remove(keys: string[]): Promise<void>;
  get(key: string): Promise<any>;
  list(): Promise<any[]>;
  table(name: "keys" | "wraps" | "meta"): SanchayTable;
  refs(keyId: string): Promise<number>;
}

/** The eviction marker, in an IndexedDB database of its own. */
export declare class IdbMarker implements Omit<SanchayTable, "get"> {
  constructor(name: string);
  put(record: { key: string }): Promise<void>;
  remove(keys: string[]): Promise<void>;
  list(): Promise<any[]>;
}

export interface SanchayLimits {
  owner: string;
  /** The host key of the first row format: only to read rows an older version sealed. */
  key?: () => Promise<CryptoKey>;
  /** Default none (see the journal options). */
  bytesMax?: number | null;
  /** Default none (see the journal options). */
  ageMaxMs?: number | null;
}

export interface SanchayOptions {
  onDropped?: (dropped: Dropped) => void;
  onWriteFailed?: (failure: { code: string; message: string }) => void;
  onKeyLost?: (report: KeyLost) => void;
  onEvicted?: (report: Evicted) => void;
  onWrote?: (bytes: number) => void;
  onFreed?: (bytes: number) => void;
  /** A store apart from the journal's (another database): eviction is told against it. */
  marker?: Omit<SanchayTable, "get"> | null;
  now?: () => number;
  chunkSamples?: number;
}

/** A report of lost parts kept for the hub until it takes it (`lostOnDevice`). */
export interface LostReport {
  key: string;
  part: number;
  last: number;
  why: "keyLost";
  bytes: number;
}

export type ReplayRow =
  | { kind: "sound"; part: number; partStart: number; offset: number; pcm: Int16Array }
  | { kind: "cut"; part: number; partStart: number; length: number; voiced: boolean; mark: Record<string, unknown> }
  | { kind: "discard"; part: number; partStart: number };

/** The device journal of one signed-in person. */
export declare class Journal {
  constructor(store: SanchayStore, limits: SanchayLimits, options?: SanchayOptions);
  /** At start: evicted rows and lost keys, each told once. */
  openJournal(): Promise<{ evicted: Evicted | null; keyLost: KeyLost[] }>;
  sound(dictationId: string, part: number, partStart: number, offset: number, pcm: Int16Array): Promise<void>;
  cut(dictationId: string, part: number, partStart: number, length: number, voiced: boolean, mark?: Record<string, unknown>): Promise<void>;
  discard(dictationId: string, part: number, partStart: number): Promise<void>;
  flushAll(dictationId: string): Promise<void>;
  finished(dictationId: string, parts: number[]): Promise<void>;
  heal(dictationId: string): Promise<number>;
  from(dictationId: string, part: number, offset: number): Promise<ReplayRow[]>;
  kept(owner?: string): Promise<Array<{ dictationId: string; parts: number; bytes: number; oldestAtMs: number }>>;
  purge(dictationId: string, reason?: string): Promise<Dropped>;
  purgeOwner(owner: string): Promise<Dropped[]>;
  expire(): Promise<Dropped[]>;
  rehome(fromId: string, toId: string, floor?: { part: number; start: number } | null): Promise<{ rows: number; partShift: number; startShift: number }>;
  /** New recordings use a new wrapping key; old rows stay readable until sent. */
  rotateKey(): Promise<{ rotatedAtMs: number }>;
  /** Refused with `unsentKept` (detail {@link UnsentKept}) unless all is sent or `discard`. */
  signOut(options?: { discard?: boolean }): Promise<{ dropped: Dropped[] }>;
  lostReports(dictationId: string): Promise<LostReport[]>;
  lostSent(dictationId: string, key: string): Promise<void>;
  unseal(row: object): Promise<Int16Array>;
}
export { Journal as Sanchay };

export declare class JournalError extends Error {
  readonly code: "INVALID_OPTIONS" | "wrongOwner" | "room" | "keyLost" | "unreadable" | "unsentKept";
  readonly detail?: UnsentKept;
}

export interface QuotaWatchOptions {
  estimate: () => Promise<{ usage?: number; quota?: number }>;
  persisted?: boolean | null;
  softRatio?: number;
  softBytes?: number;
  hardRatio?: number;
  hardBytes?: number;
  ephemeralBelowBytes?: number;
  onEvent?: (event: { kind: "quotaLow" | "quotaFull" | "quotaOk" | "ephemeralStorage" } & QuotaStatus) => void;
}

/** The device's room: soft and hard caps over navigator.storage.estimate(). */
export declare class Quota {
  constructor(options: QuotaWatchOptions);
  readonly state: "ok" | "quotaLow" | "quotaFull";
  refresh(): Promise<"ok" | "quotaLow" | "quotaFull">;
  wrote(bytes: number): void;
  freed(bytes: number): void;
  status(): QuotaStatus;
  /** Before a new recording: refused with `quotaFull` unless the state is ok. */
  mayStart(): Promise<void>;
  mayWrite(): boolean;
}

export declare class QuotaError extends Error {
  readonly code: "INVALID_OPTIONS" | "quotaFull";
  readonly detail?: QuotaStatus;
}

/** The parts an event of the hub says are finished. */
export declare function finishedParts(event: unknown): number[];
