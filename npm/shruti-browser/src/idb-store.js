// The device journal's rows in IndexedDB: one object store, keyed by the row's key.

function done(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export class IdbStore {
  /** The name carries the rows' schema: a later schema gets a database of its own. */
  constructor(name = "symlab-shruti-journal-v1") {
    this.name = name;
    this.db = null;
  }

  async open() {
    if (this.db) return this.db;
    const request = indexedDB.open(this.name, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("rows", { keyPath: "key" });
    this.db = await done(request);
    return this.db;
  }

  async tx(mode, work) {
    const db = await this.open();
    const tx = db.transaction("rows", mode, { durability: "strict" });
    const result = work(tx.objectStore("rows"));
    await new Promise((resolve, reject) => {
      tx.oncomplete = resolve;
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
    return result;
  }

  put(row) {
    return this.tx("readwrite", (store) => {
      store.put(row);
    });
  }

  remove(keys) {
    return this.tx("readwrite", (store) => {
      for (const key of keys) store.delete(key);
    });
  }

  async get(key) {
    const db = await this.open();
    return done(db.transaction("rows", "readonly").objectStore("rows").get(key));
  }

  async list() {
    const db = await this.open();
    return done(db.transaction("rows", "readonly").objectStore("rows").getAll());
  }
}
