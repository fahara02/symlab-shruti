// IndexedDB for one emulated browser profile: the part the engine's journal uses (one object
// store per database, keyed by a key path; put, delete, get, getAll; transactions that complete
// after their requests). Rows are structured clones, as IndexedDB keeps them, and they outlive
// tabs and workers: a browser restart finds them again. Maya reads them to count orphan rows.

class Request {
  constructor() {
    this.onsuccess = null;
    this.onerror = null;
    this.result = undefined;
    this.error = null;
  }
}

export class FakeIndexedDB {
  constructor() {
    /** name -> { version, stores: Map<storeName, { keyPath, rows: Map }> } */
    this.databases = new Map();
    /** When set, every write throws this error's name (a full disk, site data cleared). */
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
      const upgrade = !db || db.version < version;
      if (!db) {
        db = { version, stores: new Map() };
        this.databases.set(name, db);
      }
      request.result = this.handle(db);
      if (upgrade) {
        db.version = version;
        request.onupgradeneeded?.({ target: request });
      }
      request.onsuccess?.({ target: request });
    }, 0);
    return request;
  }

  handle(db) {
    const idb = this;
    return {
      createObjectStore(storeName, { keyPath }) {
        db.stores.set(storeName, { keyPath, rows: new Map() });
      },
      transaction(storeName, mode) {
        const store = db.stores.get(storeName);
        const tx = { oncomplete: null, onerror: null, onabort: null, error: null };
        let pending = 0;
        let failed = null;
        const finish = () => {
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
        const write = () => {
          if (mode !== "readwrite") throw Object.assign(new Error("read-only transaction"), { name: "ReadOnlyError" });
          if (idb.failWrites) throw Object.assign(new Error(idb.failWrites), { name: idb.failWrites });
        };
        tx.objectStore = () => ({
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
        });
        // A transaction with no request completes too.
        setTimeout(() => {
          if (pending === 0) finish();
        }, 0);
        return tx;
      },
    };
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
