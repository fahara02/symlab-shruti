// The dictation's link to the hub across the faults the seeded suite found: a browser restart
// (the kept recording is sent on attach, once), the kept-parts count shown while offline, the
// spoken time of a part under a look-back, and the reconnect pause asked to stay short while
// sound waits.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
  return ready();
}

/** A hub that records what reaches it and hears a cut once all its sound came. */
function fakeHub({ gone = new Set() } = {}) {
  const hub = { dictations: new Map(), sessions: [], options: [], next: 1 };
  const record = (id) => {
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: new Map(), commands: [], ended: new Set() });
    return hub.dictations.get(id);
  };
  hub.covered = (id, part) => {
    const got = record(id).sound.get(part) ?? new Map();
    let end = 0;
    for (const [offset, length] of [...got].sort((a, b) => a[0] - b[0])) if (offset <= end) end = Math.max(end, offset + length);
    return end;
  };
  const hear = (id, r, options) => {
    for (const command of r.commands) {
      if (command.kind !== "cut" || r.ended.has(command.part) || hub.covered(id, command.part) < command.length) continue;
      r.ended.add(command.part);
      const phrase = { part: command.part, start: command.partStart, length: command.length, text: "heard" };
      setTimeout(() => options.onMessage({ kind: "event", event: { seq: 0, kind: "phrase", phrase } }), 1);
    }
  };
  hub.connect = async (options) => {
    hub.options.push(options);
    const id = options.hello.kind === "open" ? `d${hub.next++}` : options.hello.dictationId;
    if (gone.has(id)) throw { refusal: { kind: "gone" } };
    const r = record(id);
    const session = {
      dictationId: id,
      lastSeq: 0,
      up: true,
      async send(command) {
        if (!session.up) throw new Error("disconnected");
        r.commands.push(command);
        hear(id, r, options);
        return { kind: "taken" };
      },
      async sound({ part, offset, pcm }) {
        if (!session.up) throw new Error("disconnected");
        const expected = hub.covered(id, part);
        if (offset > expected) return { kind: "refused", why: { kind: "gap", expected } };
        const got = r.sound.get(part) ?? new Map();
        got.set(offset, pcm.length);
        r.sound.set(part, got);
        hear(id, r, options);
        return { kind: "taken" };
      },
      async sync() {},
      async close() {
        session.up = false;
      },
      drop() {
        session.up = false;
        options.onState("reconnecting");
      },
      back() {
        session.up = true;
        options.onState("open");
      },
    };
    hub.sessions.push(session);
    options.onState("open");
    options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: 0, nextPart: 0 });
    return session;
  };
  return hub;
}

/** One worker (a coordinator) on a device store; a browser restart makes a new one on the same store. */
async function worker({ store, key, hub, cutting = POLICY, gone }) {
  const journal = new Journal(store, { owner: "ann", key: async () => key }, { chunkSamples: 16_000 });
  const inbox = [];
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting,
    detector: {},
    journal,
    micLock: async () => () => {},
    tabGone: () => new Promise(() => {}),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {};
    },
    now: () => Date.now(),
  });
  coordinator.addTab("a", (message) => {
    inbox.push(message);
    if (message.t === "goneWanted") coordinator.fromTab("a", { t: "gone", ask: message.ask, dictationId: gone });
  });
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab("a", { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  const stateOf = (id) => inbox.findLast((m) => m.t === "state" && m.dictationId === id)?.state;
  return { coordinator, journal, call, stateOf, inbox };
}

function speakFor(port, ms, size = 6000) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i) % (size * 2 + 1)) - size;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
  }
}

/** A first worker speaks offline (nothing reaches the hub), then the browser restarts. */
async function keptOffline({ hub, store, key, ms }) {
  const first = await worker({ store, key, hub });
  await first.call({ t: "attach", dictationId: "v1", role: "speaker" });
  hub.sessions.at(-1).drop();
  const port = {};
  await first.call({ t: "speak", dictationId: "v1", port });
  speakFor(port, ms);
  // Everything the worker took is written (a crash loses at most its last chunk; here none).
  await first.journal.flushAll("v1");
  await first.journal.queue;
  return first;
}

test("after a browser restart, attaching sends the kept recording, every row once, and the journal drains", async () => {
  const hub = fakeHub();
  const store = new MemoryStore();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  // 9 s: part 0 is cut at the hard limit (8 s); part 1 is open when the browser goes.
  await keptOffline({ hub, store, key, ms: 9_000 });
  assert.equal(hub.dictations.get("v1").commands.length, 0, "nothing reached the hub before the restart");
  const kinds = (await store.list()).map((r) => `${r.part}:${r.kind}`);
  assert.ok(kinds.includes("0:cut") && kinds.includes("1:sound") && !kinds.includes("1:cut"), kinds.join(" "));

  const again = await worker({ store, key, hub });
  const kept = await again.call({ t: "kept" });
  assert.equal(kept.find((k) => k.dictationId === "v1")?.parts, 2);
  await again.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.ok(await until(async () => (await store.list()).length === 0, 3_000), `rows left: ${(await store.list()).map((r) => `${r.part}@${r.offset}:${r.kind}`).join(" ")}`);
  const cuts = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.deepEqual(cuts.map((c) => [c.part, c.partStart, c.length]), [[0, 0, 128_000], [1, 128_000, 16_000]], "each kept part cut once, the open one where its kept sound ends");
  assert.equal(hub.covered("v1", 0), 128_000);
  assert.equal(hub.covered("v1", 1), 16_000);
  // Speaking on goes on after the kept parts, never over them.
  const port = {};
  await again.call({ t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  await again.call({ t: "stopSpeaking", dictationId: "v1" });
  await tick();
  const last = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut").at(-1);
  assert.deepEqual([last.part, last.partStart], [2, 144_000]);
});

test("after a browser restart, a dictation gone meanwhile takes the kept recording to the one in its place", async () => {
  const gone = new Set();
  const hub = fakeHub({ gone });
  const store = new MemoryStore();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  await keptOffline({ hub, store, key, ms: 3_000 });
  gone.add("v1");
  const again = await worker({ store, key, hub, gone: "v2" });
  await again.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.ok(await until(async () => (await store.list()).length === 0, 3_000), `rows left: ${(await store.list()).map((r) => `${r.dictationId}/${r.part}:${r.kind}`).join(" ")}`);
  const cuts = hub.dictations.get("v2").commands.filter((c) => c.kind === "cut");
  assert.deepEqual(cuts.map((c) => [c.part, c.length, c.rehomedFrom?.dictationId]), [[0, 48_000, "v1"]]);
});

test("while offline, the kept-parts count follows every cut", async () => {
  const hub = fakeHub();
  const store = new MemoryStore();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const w = await worker({ store, key, hub });
  await w.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await w.call({ t: "speak", dictationId: "v1", port });
  hub.sessions.at(-1).drop();
  assert.deepEqual(w.stateOf("v1"), { kind: "offline", keptParts: 0 });
  speakFor(port, 9_000); // one cut at the hard limit
  assert.deepEqual(w.stateOf("v1"), { kind: "offline", keptParts: 1 });
  speakFor(port, 8_000);
  assert.deepEqual(w.stateOf("v1"), { kind: "offline", keptParts: 2 });
});

test("a part's spoken time is when its first sample arrived, not when the look-back let it go", async () => {
  const hub = fakeHub();
  const store = new MemoryStore();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const w = await worker({ store, key, hub, cutting: { ...POLICY, lookBackMs: 300 } });
  await w.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await w.call({ t: "speak", dictationId: "v1", port });
  const realNow = Date.now;
  let clock = 1_800_000_000_000;
  Date.now = () => clock;
  const firstFrames = [];
  try {
    // Each 20 ms frame arrives 20 ms after the one before it.
    for (const ms of [9_000, 2_000]) {
      firstFrames.push(clock + 20);
      for (let i = 0; i < ms / 20; i++) {
        clock += 20;
        speakFor(port, 20);
      }
      if (ms === 9_000) {
        // The part after the hard cut (8 s) began 8 s in; label() cuts the second part here.
        await w.call({ t: "label", dictationId: "v1", label: "x" });
      }
    }
  } finally {
    Date.now = realNow;
  }
  await w.call({ t: "stopSpeaking", dictationId: "v1" });
  await tick();
  const cuts = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.ok(cuts.length >= 3, `cuts: ${cuts.length}`);
  const arrivalOf = (sample) => 1_800_000_000_000 + (Math.floor(sample / 320) + 1) * 20;
  for (const cut of cuts) {
    const off = cut.saidAtMs - arrivalOf(cut.partStart);
    assert.ok(Math.abs(off) <= 20, `part ${cut.part}: saidAtMs ${off > 0 ? "+" : ""}${off} ms from its first frame`);
  }
  assert.equal(cuts[0].saidAtMs, firstFrames[0]);
});

test("the link is asked to reconnect quickly while a capture speaks or parts wait", async () => {
  const hub = fakeHub();
  const store = new MemoryStore();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const w = await worker({ store, key, hub });
  await w.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const options = hub.options.at(-1);
  assert.equal(typeof options.urgent, "function");
  assert.equal(options.urgent(), false, "nothing waits");
  const port = {};
  await w.call({ t: "speak", dictationId: "v1", port });
  assert.equal(options.urgent(), true, "a capture speaks");
});
