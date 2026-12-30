// IndexedDB for one emulated browser profile: the part the engine's journal uses (databases with
// versions and an upgrade transaction, several object stores keyed by a key path, indexes that
// count, put, delete, get, getAll; transactions that complete after their requests). Rows are
// structured clones, as IndexedDB keeps them, and they outlive tabs and workers: a browser restart
// finds them again. Maya reads them to count orphan rows.

class Request {
  constructor() {
    this.onsuccess = null;
    this.onerror = null;
    this.result = undefined;
    this.error = null;
    this.transaction = null;
  }
}

const names = (map) => ({ contains: (name) => map.has(name), get length() { return map.size; } });

export class FakeIndexedDB {
  constructor() {
    /** name -> { version, stores: Map<storeName, { keyPath, rows: Map, indexes: Map }> , handles: Set } */
    this.databases = new Map();
    /** When set, every write throws an error of this name (a full disk, site data cleared). */
    this.failWrites = null;
  }

  /** The `indexedDB` of a scope (the same databases for every tab and worker). */
  api() {
    return { open: (name, version = 1) => this.open(name, version) };
  }

  open(name, version) {
    const request = new Request();
    setTimeout(() => {
      let db = this.databases.get(name);
      if (!db) {
        db = { version: 0, stores: new Map(), handles: new Set() };
        this.databases.set(name, db);
      }
      if (version < db.version) {
        request.error = Object.assign(new Error("a newer version is open"), { name: "VersionError" });
        request.onerror?.({ target: request });
        return;
      }
      const upgrade = db.version < version;
      if (upgrade) for (const other of db.handles) other.onversionchange?.({ oldVersion: db.version, newVersion: version });
      const handle = this.handle(db);
      db.handles.add(handle);
      request.result = handle;
      if (upgrade) {
        db.version = version;
        request.transaction = { objectStore: (storeName) => this.storeApi(db, storeName, "versionchange", { op: (work) => { const r = new Request(); try { r.result = work(); } catch (e) { r.error = e; } return r; } }) };
        request.onupgradeneeded?.({ target: request, oldVersion: version - 1, newVersion: version });
        request.transaction = null;
      }
      request.onsuccess?.({ target: request });
    }, 0);
    return request;
  }

  storeApi(db, storeName, mode, { op }) {
    const idb = this;
    const store = db.stores.get(storeName);
    if (!store) throw Object.assign(new Error(`no store ${storeName}`), { name: "NotFoundError" });
    const write = () => {
      if (mode === "readonly") throw Object.assign(new Error("read-only transaction"), { name: "ReadOnlyError" });
      if (idb.failWrites) throw Object.assign(new Error(idb.failWrites), { name: idb.failWrites });
    };
    return {
      indexNames: names(store.indexes),
      createIndex(indexName, keyPath) {
        store.indexes.set(indexName, { keyPath });
      },
      index(indexName) {
        const index = store.indexes.get(indexName);
        return {
          count: (value) => op(() => [...store.rows.values()].filter((row) => value === undefined || row[index.keyPath] === value).length),
          getAll: (value) => op(() => [...store.rows.values()].filter((row) => value === undefined || row[index.keyPath] === value).map((row) => structuredClone(row))),
        };
      },
      put(row) {
        return op(() => {
          write();
          store.rows.set(row[store.keyPath], structuredClone(row));
          return row[store.keyPath];
        });
      },
      delete(key) {
        return op(() => {
          write();
          store.rows.delete(key);
        });
      },
      get(key) {
        return op(() => {
          const row = store.rows.get(key);
          return row === undefined ? undefined : structuredClone(row);
        });
      },
      getAll() {
        return op(() => [...store.rows.values()].map((row) => structuredClone(row)));
      },
      count() {
        return op(() => store.rows.size);
      },
    };
  }

  handle(db) {
    const idb = this;
    const handle = {
      onversionchange: null,
      get objectStoreNames() {
        return names(db.stores);
      },
      get version() {
        return db.version;
      },
      close() {
        db.handles.delete(handle);
      },
      createObjectStore(storeName, { keyPath } = {}) {
        db.stores.set(storeName, { keyPath, rows: new Map(), indexes: new Map() });
        return idb.storeApi(db, storeName, "versionchange", { op: (work) => { const r = new Request(); r.result = work(); return r; } });
      },
      transaction(storeNames, mode = "readonly") {
        const tx = { oncomplete: null, onerror: null, onabort: null, error: null };
        let pending = 0;
        let failed = null;
        let finished = false;
        const finish = () => {
          if (finished) return;
          finished = true;
          setTimeout(() => {
            if (failed) {
              tx.error = failed;
              tx.onerror?.({ target: tx });
              tx.onabort?.({ target: tx });
            } else tx.oncomplete?.({ target: tx });
          }, 0);
        };
        const op = (work) => {
          const request = new Request();
          pending += 1;
          setTimeout(() => {
            try {
              request.result = work();
              request.onsuccess?.({ target: request });
            } catch (error) {
              failed = error;
              request.error = error;
              request.onerror?.({ target: request });
            }
            pending -= 1;
            if (pending === 0) finish();
          }, 0);
          return request;
        };
        tx.objectStore = (storeName) => idb.storeApi(db, storeName, mode, { op });
        // A transaction with no request completes too.
        setTimeout(() => {
          if (pending === 0) finish();
        }, 0);
        return tx;
      },
    };
    return handle;
  }

  /** The rows of a database's store, without cloning (for counting). */
  rows(name = "symlab-shruti-journal-v1", storeName = "rows") {
    return [...(this.databases.get(name)?.stores.get(storeName)?.rows.values() ?? [])];
  }

  /** Site data cleared: every database goes. */
  clear() {
    this.databases.clear();
  }
}
