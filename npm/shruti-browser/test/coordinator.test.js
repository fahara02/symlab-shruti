import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
/** Waits until `ready()` holds (async work such as sealing takes its time on a busy machine). */
async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
}

/** A fake hub: one record per dictation of the sound and commands that reached it. */
function fakeHub() {
  const hub = { dictations: new Map(), sessions: [], next: 1 };
  hub.connect = async (options) => {
    const id = options.hello.kind === "open" ? `d${hub.next++}` : options.hello.dictationId;
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: new Map(), commands: [] });
    const record = hub.dictations.get(id);
    const session = {
      dictationId: id,
      lastSeq: 0,
      up: true,
      options,
      async send(command) {
        if (!session.up) throw new Error("disconnected");
        record.commands.push(command);
        return { kind: "taken" };
      },
      async sound({ part, offset, pcm }) {
        if (!session.up) throw new Error("disconnected");
        const got = record.sound.get(part) ?? new Map();
        got.set(offset, pcm.length);
        record.sound.set(part, got);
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
    options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: 0 });
    return session;
  };
  /** The samples a part has, from 0 without a hole. */
  hub.covered = (id, part) => {
    const got = hub.dictations.get(id)?.sound.get(part) ?? new Map();
    let end = 0;
    for (const [offset, length] of [...got].sort((a, b) => a[0] - b[0])) if (offset <= end) end = Math.max(end, offset + length);
    return end;
  };
  return hub;
}

async function setup({ journal = true } = {}) {
  const hub = fakeHub();
  const gone = new Map();
  const dropped = [];
  let micHeld = false;
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const j = journal ? new Journal(new MemoryStore(), { owner: "ann", key: async () => key, bytesMax: 50_000_000, ageMaxMs: 3_600_000 }, { onDropped: (d) => dropped.push(d), chunkSamples: 1_600 }) : null;
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting: POLICY,
    detector: {},
    journal: j,
    micLock: async (steal) => {
      if (micHeld && !steal) throw new Error("held");
      micHeld = true;
      return () => {
        micHeld = false;
      };
    },
    tabGone: (tabId) => new Promise((resolve) => gone.set(tabId, resolve)),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {
        port.closed = true;
      };
    },
    now: () => Date.now(),
  });
  const tabs = {};
  for (const name of ["a", "b"]) {
    const inbox = [];
    tabs[name] = inbox;
    coordinator.addTab(name, (message) => inbox.push(message));
  }
  const call = async (tabId, message) => {
    const req = Math.random();
    await coordinator.fromTab(tabId, { ...message, req });
    const reply = tabs[tabId].findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  const stateOf = (tabId, id) => tabs[tabId].findLast((m) => m.t === "state" && m.dictationId === id)?.state;
  return { hub, coordinator, tabs, call, stateOf, gone, dropped };
}

/** Frames of loud "voice" (20 ms each) through a fake Ison port. */
function speakFor(port, ms, size = 6000) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i) % (size * 2 + 1)) - size;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
  }
}

test("one speaker per dictation: a second tab is refused, then takes over cleanly", async () => {
  const { call, stateOf, tabs } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await call("a", { t: "speak", dictationId: "v1", port: portA });
  assert.equal(stateOf("a", "v1").kind, "speaking");
  assert.equal(stateOf("b", "v1").kind, "speakerElsewhere");
  await assert.rejects(call("b", { t: "speak", dictationId: "v1", port: {} }), { code: "speakerElsewhere" });
  const portB = {};
  await call("b", { t: "speak", dictationId: "v1", port: portB, steal: true });
  assert.equal(stateOf("a", "v1").kind, "replaced");
  assert.equal(stateOf("b", "v1").kind, "speaking");
  assert.ok(portA.closed, "the old capture is told to stop");
  assert.ok(tabs.a.some((m) => m.t === "stopCapture" && m.why === "replaced"));
});

test("sound is split at each cut, kept, and every part reaches the hub whole", async () => {
  const { call, hub } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 9_000);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await tick();
  const cuts = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.deepEqual(cuts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, 128_000],
    [1, 128_000, 16_000],
  ]);
  for (const cut of cuts) assert.equal(hub.covered("v1", cut.part), cut.length, `part ${cut.part} whole`);
});

test("a speaking tab that crashes pauses the dictation at its sample; another tab may take over", async () => {
  const { call, stateOf, gone, hub, coordinator } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 2_000);
  gone.get("a")();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("b", "v1").kind, "speakerGone");
  await until(() => hub.dictations.get("v1").commands.at(-1)?.kind === "pause");
  const commands = hub.dictations.get("v1").commands;
  assert.deepEqual(commands.slice(-2).map((c) => c.kind), ["cut", "pause"]);
  assert.equal(commands.at(-2).length, 32_000);
  assert.equal(coordinator.mic, null, "the microphone is free");
  await call("b", { t: "speak", dictationId: "v1", port: {} });
  assert.equal(stateOf("b", "v1").kind, "speaking");
  assert.equal(commands.at(-1).kind, "unpause");
});

test("one microphone per device: another dictation is refused, then moved with its sample kept", async () => {
  const { call, stateOf, hub } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "n1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  assert.deepEqual(stateOf("b", "n1"), { kind: "micElsewhere", dictationId: "v1" });
  await assert.rejects(call("b", { t: "speak", dictationId: "n1", port: {} }), { code: "micElsewhere" });
  await call("b", { t: "speak", dictationId: "n1", port: {}, steal: true });
  assert.equal(stateOf("a", "v1").kind, "paused");
  assert.equal(stateOf("b", "n1").kind, "speaking");
  assert.deepEqual(hub.dictations.get("v1").commands.map((c) => c.kind), ["cut", "pause"]);
});

test("sound taken while offline reaches the hub after the reconnect, from the device journal", async () => {
  const { call, hub, coordinator } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  await tick();
  const session = hub.sessions.at(-1);
  session.drop();
  speakFor(port, 2_000);
  await tick();
  await coordinator.env.journal.queue;
  session.back();
  await until(() => hub.covered("v1", 0) >= 48_000);
  speakFor(port, 1_000);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(() => hub.covered("v1", 0) === 64_000);
  assert.equal(hub.covered("v1", 0), 64_000, "every sample, offline ones included");
});

test("a revoke ends every tab with the host's reason and drops the device's rows", async () => {
  const { call, stateOf, hub, dropped } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "viewer" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  await tick();
  hub.sessions.at(-1).options.onMessage({ kind: "closed", reason: "revoked", detail: "consentWithdrawn" });
  await tick();
  await tick();
  assert.deepEqual(stateOf("b", "v1"), { kind: "ended", reason: "revoked", detail: "consentWithdrawn" });
  assert.deepEqual(dropped.map((d) => [d.dictationId, d.reason]), [["v1", "revoked"]]);
  assert.ok(port.closed);
});
