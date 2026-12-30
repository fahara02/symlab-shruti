// Web Locks for one emulated browser profile (one origin), exclusive mode, as the engine uses
// them: `request(name, [options], callback)` with `ifAvailable` and `steal`, and `query()`. Each
// tab and worker asks through its own client, so a crashed tab's locks are let go at once
// (`dropClient`), as a browser does when a document or worker dies, and its waiting requests go.

export class LockManager {
  constructor() {
    /** name -> { client, release, abort } */
    this.held = new Map();
    /** name -> [{ client, grant, abort }] in order */
    this.waiting = new Map();
    this.nextClient = 1;
  }

  /** The `navigator.locks` of one tab or worker. */
  client(label = `client${this.nextClient++}`) {
    const manager = this;
    return {
      label,
      request(name, a, b) {
        const options = typeof a === "function" ? {} : a ?? {};
        const callback = typeof a === "function" ? a : b;
        return manager.request(label, name, options, callback);
      },
      async query() {
        return {
          held: [...manager.held].map(([name, h]) => ({ name, mode: "exclusive", clientId: h.client })),
          pending: [...manager.waiting].flatMap(([name, list]) => list.map((w) => ({ name, mode: "exclusive", clientId: w.client }))),
        };
      },
    };
  }

  request(client, name, options, callback) {
    return new Promise((resolve, reject) => {
      const run = () => {
        let result;
        try {
          result = Promise.resolve(callback({ name, mode: "exclusive" }));
        } catch (error) {
          result = Promise.reject(error);
        }
        let settled = false;
        const release = () => {
          if (settled) return;
          settled = true;
          if (this.held.get(name)?.client === client && this.held.get(name)?.run === run) this.held.delete(name);
          this.grantNext(name);
        };
        this.held.set(name, { client, run, release, abort: (error) => { release(); reject(error); } });
        result.then(
          (value) => {
            release();
            resolve(value);
          },
          (error) => {
            release();
            reject(error);
          },
        );
      };
      if (options.steal) {
        const holder = this.held.get(name);
        // The thief holds it from now: the holder's release cannot hand it to a waiter.
        this.held.set(name, { client, run: null, release: () => {}, abort: () => {} });
        if (holder) holder.abort(Object.assign(new Error("the lock was stolen"), { name: "AbortError" }));
        queueMicrotask(run);
        return;
      }
      if (this.held.has(name) || (this.waiting.get(name)?.length ?? 0) > 0) {
        if (options.ifAvailable) {
          Promise.resolve()
            .then(() => callback(null))
            .then(resolve, reject);
          return;
        }
        const list = this.waiting.get(name) ?? [];
        list.push({ client, grant: run, abort: reject });
        this.waiting.set(name, list);
        return;
      }
      // Taken now (synchronously), so a second request in the same turn waits behind it.
      this.held.set(name, { client, run: null, release: () => {}, abort: () => {} });
      queueMicrotask(run);
    });
  }

  grantNext(name) {
    if (this.held.has(name)) return;
    const list = this.waiting.get(name);
    if (!list || list.length === 0) return;
    const next = list.shift();
    if (list.length === 0) this.waiting.delete(name);
    this.held.set(name, { client: next.client, run: null, release: () => {}, abort: () => {} });
    queueMicrotask(next.grant);
  }

  /** A tab or worker died: its locks go (others waiting get them), its waiting requests vanish. */
  dropClient(client) {
    for (const [name, list] of this.waiting) {
      const kept = list.filter((w) => w.client !== client);
      if (kept.length === 0) this.waiting.delete(name);
      else this.waiting.set(name, kept);
    }
    for (const [name, holder] of [...this.held]) {
      if (holder.client !== client) continue;
      this.held.delete(name);
      this.grantNext(name);
    }
  }

  /** Names held now, for checks. */
  names() {
    return [...this.held.keys()];
  }
}
