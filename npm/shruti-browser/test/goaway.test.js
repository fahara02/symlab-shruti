// A hub that drains before a restart: the worker core with the real client (npm/shruti-client)
// against Maya's model of the hub (its WebSocket protocol, its drain: `goAway` to every session,
// `draining` refusals, the sound in memory lost on the stop, `sendAgainFrom` after the start).
// The client comes back after `retryAfterMs`, counts no failure, and the device journal sends
// every part the hub had not finished again, once.

import { test } from "node:test";
import assert from "node:assert/strict";
import { connect } from "../../shruti-client/index.js";
import { FakeHub } from "../../shruti-maya/src/fake-hub.js";
import { script } from "../../shruti-maya/src/recogniser.js";
import { seeded } from "../../shruti-maya/src/prng.js";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";

const POLICY = { minPartMs: 1500, breathMs: 650, longPauseMs: 1000, softMaxMs: 2500, hardMaxMs: 3000 };
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(ready, ms = 5_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await wait(10);
  return ready();
}

/** Frames of a loud voice (20 ms each), into a fake Ison port; the samples sent. */
function speakFor(port, ms) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i) % 12001) - 6000;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
  }
  return (ms / 20) * 320;
}

async function setup() {
  const hub = new FakeHub(seeded(7, "hub"), script(seeded(7, "hear"), { latency: [5, 20] }));
  const hellos = [];
  const hello = hub.hello.bind(hub);
  hub.hello = (socket, value) => {
    hellos.push({ at: Date.now(), kind: value.kind });
    return hello(socket, value);
  };
  const sessions = [];
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const journal = new Journal(new MemoryStore(), { owner: "ann", key: async () => key }, { chunkSamples: 1_600 });
  const coordinator = new Coordinator({
    connect: async (options) => {
      const session = await connect(options);
      sessions.push(session);
      return session;
    },
    url: hub.url,
    transport: "ws",
    cutting: POLICY,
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
  const inbox = [];
  // The tab answers the worker's token asks at once (no token: the fake hub needs none).
  coordinator.addTab("a", (message) => {
    inbox.push(message);
    if (message.t === "tokenWanted") queueMicrotask(() => coordinator.fromTab("a", { t: "token", ask: message.ask, token: null }));
  });
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab("a", { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  return { hub, hellos, sessions, journal, call, inbox };
}

// covers: REQ-SANCHAY-014
test("on goAway the client comes back after retryAfterMs without a failure, and the device journal loses nothing", async () => {
  const before = globalThis.WebSocket;
  const { hub, hellos, sessions, journal, call, inbox } = await setup();
  globalThis.WebSocket = hub.WebSocket;
  try {
    const { dictationId } = await call({ t: "open", profile: "maya", role: "speaker" });
    const port = {};
    await call({ t: "speak", dictationId, port });
    let spoken = speakFor(port, 4_000);
    await until(() => [...hub.dictations.values()][0].ended.size >= 1);

    // A drain: goAway to the session, then the hub stops and starts again on its journal.
    const drainAt = Date.now();
    const drained = hub.drain({ retryAfterMs: 600 });
    spoken += speakFor(port, 2_000);
    await drained;
    hub.restart();
    assert.ok(await until(() => hellos.some((h) => h.at > drainAt)), "the client came back");
    const back = hellos.find((h) => h.at > drainAt);
    assert.equal(back.kind, "attach");
    const gap = back.at - drainAt;
    assert.ok(gap >= 650 && gap < 2_000, `it came back after retryAfterMs, not a backoff: ${gap} ms`);
    assert.equal(sessions.length, 1, "the same session went on");
    assert.equal(sessions[0].failures, 0, "goAway is no failure");

    // A longer drain: hellos refused as draining wait retryAfterMs again, still no failure.
    hub.draining = 200;
    const refusedFrom = Date.now();
    for (const socket of [...hub.net.sockets]) if (socket.session) socket.goAway(200);
    spoken += speakFor(port, 1_000);
    await wait(700);
    const refused = hellos.filter((h) => h.at > refusedFrom).length;
    assert.ok(refused >= 2, `refused hellos came again after the pause: ${refused}`);
    hub.draining = null;
    await until(() => inbox.findLast((m) => m.t === "state" && m.dictationId === dictationId)?.state.kind === "speaking");
    assert.equal(sessions[0].failures, 0, "a draining refusal is no failure");

    spoken += speakFor(port, 1_000);
    await call({ t: "stopSpeaking", dictationId });
    const r = hub.dictations.get(dictationId);
    const heard = () => r.events.filter((e) => e.kind === "phrase").reduce((sum, e) => sum + e.phrase.length, 0);
    assert.ok(await until(() => heard() === spoken, 10_000), `every sample heard: ${heard()} of ${spoken}`);
    const parts = r.events.filter((e) => e.kind === "phrase").map((e) => e.phrase.part);
    assert.deepEqual(parts, [...parts.keys()], "one phrase per part, in order, none missing");
    assert.ok(!r.events.some((e) => e.kind === "missing" || e.kind === "notHeard"));
    assert.ok(await until(async () => (await journal.kept("ann")).length === 0), "no row left on the device");
  } finally {
    await call({ t: "leave", dictationId: sessions[0]?.dictationId }).catch(() => {});
    for (const session of sessions) await session.close().catch(() => {});
    globalThis.WebSocket = before;
    await hub.stop();
  }
});
