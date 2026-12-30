// The page's side (index.js) over a dedicated worker, as where there is no SharedWorker: a Worker
// has postMessage, onmessage and terminate, and no close().

import { test } from "node:test";
import assert from "node:assert/strict";

/** Web Locks enough for the page: every request is granted at once and held until released. */
const locks = {
  request(name, a, b) {
    const callback = typeof a === "function" ? a : b;
    return Promise.resolve(callback({ name }));
  },
};

/** A dedicated worker that answers like the engine's: ready, then a reply to every request. */
class FakeWorker {
  constructor() {
    this.sent = [];
    this.terminated = false;
    FakeWorker.last = this;
  }
  postMessage(message) {
    if (this.terminated) return;
    this.sent.push(message);
    const answer = message.t === "init" ? { t: "ready" } : { t: "reply", req: message.req, ok: true, value: message.t === "attach" ? { dictationId: message.dictationId, role: message.role, state: { kind: "viewing" } } : null };
    setTimeout(() => this.onmessage?.({ data: answer }), 0);
  }
  terminate() {
    this.terminated = true;
  }
}

test("closing a page on a dedicated worker leaves its dictations, lets the worker finish sending, and ends it without an error", async () => {
  const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", { value: { locks }, configurable: true });
  globalThis.Worker = FakeWorker;
  try {
    const { openShrutiBrowser } = await import("../index.js");
    const api = await openShrutiBrowser({ url: "http://hub", cutting: "engine", workerUrl: "worker.js" });
    await api.attach("v1", "viewer");
    await api.close();
    const worker = FakeWorker.last;
    const kinds = worker.sent.map((m) => m.t);
    assert.ok(kinds.indexOf("leave") < kinds.indexOf("drain"), `it leaves, then asks the worker to finish sending: ${kinds.join(", ")}`);
    assert.ok(worker.terminated, "the dedicated worker is ended");
  } finally {
    delete globalThis.Worker;
    if (saved) Object.defineProperty(globalThis, "navigator", saved);
  }
});

// covers: REQ-ISON-005
test("a mark from the worker reaches the page's onCaptureMark of its dictation, and no other", async () => {
  const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", { value: { locks }, configurable: true });
  globalThis.Worker = FakeWorker;
  try {
    const { openShrutiBrowser } = await import("../index.js");
    const api = await openShrutiBrowser({ url: "http://hub", cutting: "engine", workerUrl: "worker.js" });
    const one = await api.attach("v1", "viewer");
    const two = await api.attach("v2", "viewer");
    const heard = [];
    const other = [];
    one.onCaptureMark((mark) => heard.push(mark));
    two.onCaptureMark((mark) => other.push(mark));
    const mark = { type: "hint", atSample: 320, kind: "clipping" };
    FakeWorker.last.onmessage({ data: { t: "mark", dictationId: "v1", mark } });
    assert.deepEqual(heard, [mark]);
    assert.deepEqual(other, []);
    await api.close();
  } finally {
    delete globalThis.Worker;
    if (saved) Object.defineProperty(globalThis, "navigator", saved);
  }
});
