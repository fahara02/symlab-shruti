// Sanchay's rows in IndexedDB: the rows (keyed by the row's key, indexed by recording key), and
// beside them the recording keys (wrapped), the wrapping keys (non-extractable CryptoKeys, kept
// as IndexedDB keeps them: never readable as bytes) and a little metadata.
//
// Version 1 of the database held the rows only; version 2 adds the other stores and the index,
// and keeps every row of version 1 as it is (they are read with the host key of that version).

const VERSION = 2;
const TABLES = ["keys", "wraps", "meta"];

function done(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export class IdbStore {
  /** The name carries the rows' schema: a later, incompatible schema gets a database of its own. */
  constructor(name = "symlab-shruti-journal-v1") {
    this.name = name;
    this.db = null;
  }

  async open() {
    if (this.db) return this.db;
    const request = indexedDB.open(this.name, VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      const rows = db.objectStoreNames.contains("rows") ? request.transaction.objectStore("rows") : db.createObjectStore("rows", { keyPath: "key" });
      if (!rows.indexNames.contains("keyId")) rows.createIndex("keyId", "keyId", { unique: false });
      for (const name of TABLES) if (!db.objectStoreNames.contains(name)) db.createObjectStore(name, { keyPath: "key" });
    };
    this.db = await done(request);
    // A newer version elsewhere (an updated worker) may upgrade: this one lets go.
    this.db.onversionchange = () => {
      this.db?.close();
      this.db = null;
    };
    return this.db;
  }

  async tx(storeName, mode, work) {
    const db = await this.open();
    const tx = db.transaction(storeName, mode, { durability: "strict" });
    const result = work(tx.objectStore(storeName));
    await new Promise((resolve, reject) => {
      tx.oncomplete = resolve;
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
    return result;
  }

  put(row) {
    return this.putIn("rows", row);
  }

  remove(keys) {
    return this.removeIn("rows", keys);
  }

  get(key) {
    return this.getIn("rows", key);
  }

  list() {
    return this.listIn("rows");
  }

  /** How many rows are sealed under this recording key (by the index; no row is read). */
  async refs(keyId) {
    const db = await this.open();
    return done(db.transaction("rows", "readonly").objectStore("rows").index("keyId").count(keyId));
  }

  /** One of the stores beside the rows: `keys`, `wraps` or `meta`. */
  table(name) {
    if (!TABLES.includes(name)) throw new Error(`no table ${name}`);
    return {
      put: (record) => this.putIn(name, record),
      remove: (keys) => this.removeIn(name, keys),
      get: (key) => this.getIn(name, key),
      list: () => this.listIn(name),
    };
  }

  putIn(name, record) {
    return this.tx(name, "readwrite", (store) => {
      store.put(record);
    });
  }

  removeIn(name, keys) {
    return this.tx(name, "readwrite", (store) => {
      for (const key of keys) store.delete(key);
    });
  }

  async getIn(name, key) {
    const db = await this.open();
    return done(db.transaction(name, "readonly").objectStore(name).get(key));
  }

  async listIn(name) {
    const db = await this.open();
    return done(db.transaction(name, "readonly").objectStore(name).getAll());
  }
}

/**
 * The marker Sanchay keeps apart from its rows, in a database of its own: which dictations have
 * rows on this device, so rows the browser evicted are told at the next start.
 */
export class IdbMarker {
  constructor(name) {
    this.name = name;
    this.db = null;
  }

  async open() {
    if (this.db) return this.db;
    const request = indexedDB.open(this.name, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("marks", { keyPath: "key" });
    this.db = await done(request);
    return this.db;
  }

  async write(work) {
    const db = await this.open();
    const tx = db.transaction("marks", "readwrite");
    work(tx.objectStore("marks"));
    await new Promise((resolve, reject) => {
      tx.oncomplete = resolve;
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  }

  put(record) {
    return this.write((store) => store.put(record));
  }

  remove(keys) {
    return this.write((store) => {
      for (const key of keys) store.delete(key);
    });
  }

  async list() {
    const db = await this.open();
    return done(db.transaction("marks", "readonly").objectStore("marks").getAll());
  }
}
