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
        // As the hub: a voiced part, once cut, is heard and its phrase comes as an event.
        if (command.kind === "cut" && command.voiced !== false && hub.hears) {
          const phrase = { part: command.part, start: command.partStart, length: command.length, text: "heard" };
          setTimeout(() => options.onMessage({ kind: "event", event: { seq: 0, kind: "phrase", phrase } }), 1);
        }
        return { kind: "taken" };
      },
      async sound({ part, offset, pcm }) {
        if (!session.up) throw new Error("disconnected");
        // As the core with keepsSound: sound after a hole is refused with where it expects.
        const expected = hub.covered(id, part);
        if (offset > expected) return { kind: "refused", why: { kind: "gap", expected } };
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

async function setup({ journal = true, cutting = POLICY } = {}) {
  const hub = fakeHub();
  const gone = new Map();
  const dropped = [];
  const micHeld = new Set();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const j = journal ? new Journal(new MemoryStore(), { owner: "ann", key: async () => key, bytesMax: 50_000_000, ageMaxMs: 3_600_000 }, { onDropped: (d) => dropped.push(d), chunkSamples: 1_600 }) : null;
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting,
    detector: {},
    journal: j,
    micLock: async (steal, source = "mic") => {
      if (micHeld.has(source) && !steal) throw new Error("held");
      micHeld.add(source);
      return () => {
        micHeld.delete(source);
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
  portA.onEvent?.({ type: "end", samples: 0 });
  await tick();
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
  assert.equal(coordinator.mics.size, 0);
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
  await until(() => dropped.length > 0);
  assert.deepEqual(dropped.map((d) => [d.dictationId, d.reason]), [["v1", "revoked"]]);
  port.onEvent?.({ type: "end", samples: 0 });
  await tick();
  assert.ok(port.closed);
});

test("a speaker whose sound stops (a frozen page that keeps its lock) is treated as gone", async () => {
  const { call, stateOf, coordinator } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  coordinator.dictations.get("v1").capture.lastFrameAt -= 4_000;
  await coordinator.checkSpeakers();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("b", "v1").kind, "speakerGone");
  port.onEvent?.({ type: "end", samples: 0 });
  await tick();
  assert.ok(port.closed, "its capture is stopped");
  await call("b", { t: "speak", dictationId: "v1", port: {} });
  assert.equal(stateOf("b", "v1").kind, "speaking");
});

// covers: REQ-SANCHAY-016
test("a speaker tab frozen with its lock held (a crash through DevTools) shows speakerGone within the live watch, and is stopped at the heartbeat", async () => {
  const { call, stateOf, coordinator, tabs } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  const d = coordinator.dictations.get("v1");
  await coordinator.checkLive();
  assert.equal(stateOf("b", "v1").kind, "speakerElsewhere", "frames just came");
  // The tab's renderer froze 350 ms ago; its lock is still held (the tab is never removed).
  d.capture.lastFrameAt -= 350;
  await coordinator.checkSpeakers();
  assert.equal(stateOf("b", "v1").kind, "speakerElsewhere", "the 3 s heartbeat alone would wait");
  await coordinator.checkLive();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("b", "v1").kind, "speakerGone");
  assert.equal(d.capture, null, "the dictation is paused");
  assert.ok(!tabs.a.some((m) => m.t === "stopCapture"), "a soft gone: the tab is not told to stop");
  // No frame by the heartbeat: the tab is gone for good and told to stop.
  d.stalled.lastFrameAt -= 4_000;
  await coordinator.checkSpeakers();
  assert.ok(tabs.a.some((m) => m.t === "stopCapture" && m.why === "gone"), "stopped at the heartbeat");
  assert.equal(d.stalled, null);
  port.onEvent?.({ type: "end", samples: 0 });
  await tick();
  assert.ok(port.closed);
  await call("b", { t: "speak", dictationId: "v1", port: {} });
  assert.equal(stateOf("b", "v1").kind, "speaking");
});

/** The cuts sent for a dictation, in part order. */
const cutsOf = (hub, id) => hub.dictations.get(id).commands.filter((c) => c.kind === "cut").sort((x, y) => x.part - y.part);

// covers: REQ-SANCHAY-018
test("a live tab whose frames stop 400 ms and come back is paused once, then goes on by itself: nothing lost, parts contiguous", async () => {
  const { call, stateOf, coordinator, tabs, hub } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  const d = coordinator.dictations.get("v1");
  d.capture.lastFrameAt -= 400;
  await coordinator.checkLive();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("a", "v1").kind, "speakerGone");
  // The capture worker comes back: its frames resume the dictation, no one asked.
  speakFor(port, 1_000);
  assert.equal(stateOf("a", "v1").kind, "speaking");
  assert.equal(stateOf("b", "v1").kind, "speakerElsewhere");
  await coordinator.checkLive();
  await coordinator.checkSpeakers();
  assert.equal(stateOf("a", "v1").kind, "speaking", "frames keep coming");
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  port.onEvent({ type: "end", samples: 0 });
  await until(() => cutsOf(hub, "v1").length === 2);
  assert.ok(!tabs.a.some((m) => m.t === "stopCapture" && m.why !== "stopped"), "never told to stop but at its own stop");
  const kinds = hub.dictations.get("v1").commands.map((c) => c.kind).filter((k) => k === "pause" || k === "unpause");
  assert.deepEqual(kinds, ["pause", "unpause"], "one pause, then the automatic resume");
  const cuts = cutsOf(hub, "v1");
  assert.deepEqual(cuts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, 16_000],
    [1, 16_000, 16_000],
  ], "cut at the stall's exact sample, the next part from the very next one");
  for (const c of cuts) assert.equal(hub.covered("v1", c.part), c.length, `part ${c.part} whole`);
});

// covers: REQ-SANCHAY-018
test("a tab that takes over while the speaker is stalled wins: the stalled tab, back, is replaced", async () => {
  const { call, stateOf, coordinator, tabs } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await call("a", { t: "speak", dictationId: "v1", port: portA });
  speakFor(portA, 1_000);
  const d = coordinator.dictations.get("v1");
  d.capture.lastFrameAt -= 400;
  await coordinator.checkLive();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  const portB = {};
  await call("b", { t: "speak", dictationId: "v1", port: portB });
  assert.equal(stateOf("b", "v1").kind, "speaking");
  assert.equal(stateOf("a", "v1").kind, "replaced");
  assert.ok(tabs.a.some((m) => m.t === "stopCapture" && m.why === "replaced"), "the stalled tab is told to stop");
  speakFor(portA, 200);
  assert.equal(d.capture.tabId, "b", "its late frames take nothing back");
  assert.equal(stateOf("a", "v1").kind, "replaced");
  portA.onEvent({ type: "end", samples: 0 });
  await tick();
  assert.ok(portA.closed);
});

// covers: REQ-SANCHAY-018
test("another dictation asking for the microphone ends a stalled capture at once, never micElsewhere", async () => {
  const { call, stateOf, coordinator, tabs } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v2", role: "speaker" });
  const portA = {};
  await call("a", { t: "speak", dictationId: "v1", port: portA });
  speakFor(portA, 1_000);
  coordinator.dictations.get("v1").capture.lastFrameAt -= 400;
  await coordinator.checkLive();
  await until(() => stateOf("a", "v1")?.kind === "speakerGone");
  await call("b", { t: "speak", dictationId: "v2", port: {} });
  assert.equal(stateOf("b", "v2").kind, "speaking");
  assert.ok(tabs.a.some((m) => m.t === "stopCapture" && m.why === "gone"), "the stalled capture is stopped");
  assert.equal(stateOf("a", "v1").kind, "speakerGone", "its dictation stays paused");
});

// covers: REQ-SANCHAY-016
test("the live watch judges only a flowing capture: not before its first frame, not after micLost or a stopped context, never a pause", async () => {
  const { call, stateOf, coordinator } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  const d = coordinator.dictations.get("v1");
  const silentFor = async (ms) => {
    d.capture.lastFrameAt = Date.now() - ms;
    await coordinator.checkLive();
    await tick();
    return stateOf("b", "v1").kind;
  };
  // The microphone is still opening: no frame yet.
  assert.equal(await silentFor(1_000), "speakerElsewhere", "no frame yet");
  speakFor(port, 400);
  port.onEvent({ type: "micLost", atSample: 6_400, segment: 1, why: "suspended" });
  assert.equal(await silentFor(1_000), "speakerElsewhere", "the microphone is lost, the tab is there");
  speakFor(port, 400);
  port.onEvent({ type: "context", state: "interrupted" });
  assert.equal(await silentFor(1_000), "speakerElsewhere", "the audio context stopped");
  speakFor(port, 400);
  port.onEvent({ type: "track", state: "muted" });
  assert.equal(await silentFor(1_000), "speakerElsewhere", "a muted track");
  speakFor(port, 400);
  // This worker stalled (its look came late): the frames that waited get the heartbeat's span.
  coordinator.lastLiveCheck = Date.now() - 1_000;
  assert.equal(await silentFor(1_000), "speakerElsewhere", "a late look judges nothing");
  assert.equal(await silentFor(1_000), "speakerElsewhere", "still within the grace");
  d.capture.graceUntil = 0;
  speakFor(port, 400);
  assert.equal(await silentFor(100), "speakerElsewhere", "frames keep coming");
  // A pause: no capture is left to judge.
  await call("a", { t: "pause", dictationId: "v1" });
  assert.equal(d.capture, null);
  await coordinator.checkLive();
  assert.equal(stateOf("b", "v1").kind, "paused");
});

test("a dictation gone while offline loses nothing: its kept parts go to the host's new one, from part 0", async () => {
  const { call, hub, coordinator, tabs, dropped } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 9_000);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await coordinator.env.journal.queue;
  const d = coordinator.dictations.get("v1");
  // The tab answers the host's question with a new dictation.
  const answer = (m) => m.t === "goneWanted" && coordinator.fromTab("a", { t: "gone", ask: m.ask, dictationId: "v2" });
  const seen = tabs.a.length;
  d.fromHub({ kind: "refusal", refusal: { kind: "gone" } });
  await until(() => tabs.a.slice(seen).some((m) => m.t === "goneWanted"));
  answer(tabs.a.slice(seen).find((m) => m.t === "goneWanted"));
  await until(() => hub.covered("v2", 0) === 128_000 && hub.covered("v2", 1) === 16_000);
  assert.equal(hub.covered("v2", 0), 128_000);
  assert.deepEqual(hub.dictations.get("v2").commands.filter((c) => c.kind === "cut").map((c) => [c.part, c.partStart, c.length]), [[0, 0, 128_000], [1, 128_000, 16_000]]);
  assert.deepEqual(dropped, [], "nothing dropped");
  assert.ok(coordinator.dictations.has("v2") && !coordinator.dictations.has("v1"));
});

test("a refusal is never a reason to drop kept sound; only a revoke is", async () => {
  const { call, coordinator, dropped, stateOf } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  coordinator.dictations.get("v1").fromHub({ kind: "refusal", refusal: { kind: "unknownProfile" } });
  await until(() => stateOf("a", "v1")?.kind === "ended");
  assert.deepEqual(stateOf("a", "v1"), { kind: "ended", reason: "refused", detail: "unknownProfile" });
  await coordinator.env.journal.queue;
  assert.deepEqual(dropped, []);
  assert.equal((await coordinator.env.journal.kept()).length, 1, "the sound stays on the device");
});

test("a remote track is its own source: it captures beside the microphone, not instead of it", async () => {
  const { call, stateOf } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "c1", role: "speaker" });
  await call("a", { t: "speak", dictationId: "v1", port: {} });
  await call("b", { t: "speak", dictationId: "c1", port: {}, source: "remote" });
  assert.equal(stateOf("a", "v1").kind, "speaking");
  assert.equal(stateOf("b", "c1").kind, "speaking");
});

test("a speaker lock taken by another worker stops this capture as replaced", async () => {
  const { call, stateOf, coordinator } = await setup();
  let lost = null;
  coordinator.env.speakerLock = async (id, steal, onLost) => {
    lost = onLost;
    return () => {};
  };
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  lost();
  await until(() => stateOf("a", "v1")?.kind === "replaced");
  assert.equal(stateOf("a", "v1").kind, "replaced");
  port.onEvent?.({ type: "end", samples: 0 });
  await tick();
  assert.ok(port.closed);
});

test("a label cuts the open part and marks the parts after it; every cut says when it was said", async () => {
  const { call, hub } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000);
  await call("a", { t: "label", dictationId: "v1", label: "guest" });
  speakFor(port, 1_000);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(() => hub.dictations.get("v1").commands.filter((c) => c.kind === "cut").length === 2);
  const cuts = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.equal(cuts[0].label, undefined, "the part before the label has none");
  assert.equal(cuts[1].label, "guest");
  for (const cut of cuts) assert.ok(Number.isSafeInteger(cut.saidAtMs) && Math.abs(cut.saidAtMs - Date.now()) < 60_000);
});

test("speaking straight through a drop and the replay loses no sample and sends none out of order", async () => {
  const { call, hub } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 500);
  await tick();
  const session = hub.sessions.at(-1);
  session.drop();
  speakFor(port, 1_500);
  session.back();
  // Live sound keeps coming while the replay runs.
  for (let i = 0; i < 10; i++) {
    speakFor(port, 100);
    await new Promise((resolve) => setTimeout(resolve, 1));
  }
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(() => hub.covered("v1", 0) === 48_000, 5_000);
  assert.equal(hub.covered("v1", 0), 48_000, "3 s of sound, every sample");
});

test("a tab that was replaced sees speakerGone when the speaking tab goes, and may take over", async () => {
  const { call, stateOf, gone } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("a", { t: "speak", dictationId: "v1", port: {} });
  await call("b", { t: "speak", dictationId: "v1", port: {}, steal: true });
  assert.equal(stateOf("a", "v1").kind, "replaced");
  gone.get("b")();
  await until(() => stateOf("a", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("a", "v1").kind, "speakerGone");
});

test("a hub that has a speaker elsewhere lets this tab in as an editor showing speakerElsewhere", async () => {
  const { call, stateOf, hub, coordinator } = await setup();
  const connect = hub.connect;
  coordinator.env.connect = async (options) => {
    if (options.hello.role === "speaker") throw { refusal: { kind: "speakerPresent" } };
    return connect(options);
  };
  const joined = await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  assert.equal(joined.role, "speaker");
  assert.equal(stateOf("a", "v1").kind, "speakerElsewhere");
});

test("a capture error that is not the microphone's ends the capture without saying the microphone is blocked", async () => {
  const { call, stateOf } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  port.onEvent({ type: "error", code: "BUFFER_EXHAUSTED", message: "", sampleOffset: 0 });
  await until(() => stateOf("a", "v1")?.kind !== "speaking");
  assert.notEqual(stateOf("a", "v1").kind, "micFailed");
  await call("a", { t: "speak", dictationId: "v1", port: {} });
  assert.equal(stateOf("a", "v1").kind, "speaking", "it may speak again");
});

test("speaking again from the same tab replaces the capture; a scrap of a tail is dropped", async () => {
  const { call, hub, stateOf } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const first = {};
  await call("a", { t: "speak", dictationId: "v1", port: first });
  speakFor(first, 100);
  const second = {};
  await call("a", { t: "speak", dictationId: "v1", port: second });
  first.onEvent?.({ type: "end", samples: 0 });
  await tick();
  assert.ok(first.closed, "the old capture is stopped");
  assert.equal(stateOf("a", "v1").kind, "speaking");
  await until(() => hub.dictations.get("v1").commands.some((c) => c.kind === "discard"));
  const commands = hub.dictations.get("v1").commands;
  assert.ok(commands.some((c) => c.kind === "discard" && c.part === 0), "100 ms is too short to hold words: dropped");
  // covers: REQ-SANCHAY-013
  const discard = commands.find((c) => c.kind === "discard" && c.part === 0);
  assert.deepEqual(discard, { kind: "discard", part: 0, partStart: 0, length: 1_600, why: "short" }, "its range and why go with it");
  assert.ok(!commands.some((c) => c.kind === "cut" && c.part === 0), "and never sent to be heard");
});

test("a tab whose speaker lock another tab took sees speakerGone once that tab's lock is free", async () => {
  const { call, stateOf, coordinator } = await setup();
  let lost = null;
  let free = null;
  coordinator.env.speakerLock = async (id, steal, onLost) => {
    lost = onLost;
    return () => {};
  };
  coordinator.env.watchSpeaker = () => new Promise((resolve) => (free = resolve));
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("a", { t: "speak", dictationId: "v1", port: {} });
  lost();
  await until(() => stateOf("a", "v1")?.kind === "replaced");
  free();
  await until(() => stateOf("a", "v1")?.kind === "speakerGone");
  assert.equal(stateOf("a", "v1").kind, "speakerGone");
});

test("a part without a voice leaves nothing on the device once the hub took its cut", async () => {
  const { call, coordinator } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 1_000, 50); // the room only
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(async () => (await coordinator.env.journal.kept()).length === 0);
  assert.deepEqual(await coordinator.env.journal.kept(), [], "no orphan rows");
});

test("with a look-back, a hard cut moves back to a quiet moment and every part still arrives whole", async () => {
  const { call, hub } = await setup({ cutting: { ...POLICY, lookBackMs: 300 } });
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  // 7.9 s of voice with a quiet 40 ms at 7.8 s, then more voice.
  speakFor(port, 7_800);
  speakFor(port, 40, 30);
  speakFor(port, 1_200);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(() => hub.dictations.get("v1").commands.filter((c) => c.kind === "cut").length === 2);
  const cuts = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.ok(cuts[0].length < 128_000, `the hard cut moved back (${cuts[0].length})`);
  assert.equal(cuts[1].partStart, cuts[0].length, "the next part begins where it was cut");
  for (const cut of cuts) assert.equal(hub.covered("v1", cut.part), cut.length, `part ${cut.part} whole`);
});

test("a re-home while speaking with a look-back loses nothing and leaves no row", async () => {
  const { call, hub, coordinator, tabs } = await setup({ cutting: { ...POLICY, lookBackMs: 300 } });
  hub.hears = true;
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 9_000); // part 0 cut at the hard limit, part 1 open
  await coordinator.env.journal.queue;
  const d = coordinator.dictations.get("v1");
  const seen = tabs.a.length;
  d.fromHub({ kind: "refusal", refusal: { kind: "gone" } });
  // Speech goes on while the re-home runs.
  speakFor(port, 500);
  await until(() => tabs.a.slice(seen).some((m) => m.t === "goneWanted"));
  const ask = tabs.a.slice(seen).find((m) => m.t === "goneWanted");
  await coordinator.fromTab("a", { t: "gone", ask: ask.ask, dictationId: "v2" });
  speakFor(port, 700);
  await until(() => coordinator.dictations.has("v2") && !d.resyncing);
  speakFor(port, 800);
  await call("a", { t: "stopSpeaking", dictationId: "v2" });
  await until(() => hub.dictations.get("v2")?.commands.filter((c) => c.kind === "cut").length >= 2, 5_000);
  const cuts = hub.dictations.get("v2").commands.filter((c) => c.kind === "cut");
  // Parts heard in the old dictation before the re-home stay there; the rest moved to the new.
  const heardBefore = hub.dictations.get("v1").commands.filter((c) => c.kind === "cut" && c.voiced !== false);
  const total = [...heardBefore, ...cuts].reduce((sum, c) => sum + c.length, 0);
  assert.equal(total, 11_000 * 16, "every sample of 11 s, before, during and after the re-home");
  for (const cut of cuts) assert.equal(hub.covered("v2", cut.part), cut.length, `part ${cut.part} whole`);
  await until(async () => (await coordinator.env.journal.kept()).length === 0);
  assert.deepEqual(await coordinator.env.journal.kept(), [], "no orphan rows once heard");
});

/** Ends dictation `id` as gone and answers the host's question with `newId`. */
async function goneTo(coordinator, tabs, id, newId) {
  const d = coordinator.dictations.get(id);
  const seen = tabs.a.length;
  d.fromHub({ kind: "refusal", refusal: { kind: "gone" } });
  await until(() => tabs.a.slice(seen).some((m) => m.t === "goneWanted"));
  const ask = tabs.a.slice(seen).find((m) => m.t === "goneWanted");
  await coordinator.fromTab("a", { t: "gone", ask: ask.ask, dictationId: newId });
  await until(() => coordinator.dictations.has(newId) && !coordinator.dictations.get(newId).resyncing);
}

// covers: REQ-SERVE-053
test("a moved part's cut says where it was first cut, after a second re-home too; a part cut anew never does", async () => {
  const { call, hub, coordinator, tabs } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  speakFor(port, 9_000); // part 0 cut at the hard limit, part 1 open; the hub hears nothing yet
  await coordinator.env.journal.queue;
  await goneTo(coordinator, tabs, "v1", "v2");
  speakFor(port, 1_000);
  await call("a", { t: "stopSpeaking", dictationId: "v2" }); // part 1 is cut in v2
  await until(() => hub.dictations.get("v2")?.commands.filter((c) => c.kind === "cut").length >= 2);
  await coordinator.env.journal.queue;
  await goneTo(coordinator, tabs, "v2", "v3");
  await until(() => hub.dictations.get("v3")?.commands.filter((c) => c.kind === "cut").length >= 2);
  const cuts = (id) => hub.dictations.get(id).commands.filter((c) => c.kind === "cut").map((c) => [c.part, c.rehomedFrom ?? null]);
  assert.deepEqual(cuts("v1"), [[0, null]], "a part cut where it is sent says nothing");
  assert.deepEqual(cuts("v2"), [[0, { dictationId: "v1", part: 0 }], [1, null]]);
  assert.deepEqual(cuts("v3"), [[0, { dictationId: "v1", part: 0 }], [1, { dictationId: "v2", part: 1 }]], "the first origin is kept");
});

// covers: REQ-SANCHAY-012
test("under voicedRule share a silent stretch is discarded on the device; under any it is sent", async () => {
  const silentThenSpeech = (port) => {
    speakFor(port, 10_000, 3); // near silence: every sample within ±3
    speakFor(port, 3_000);
  };
  const shared = await setup({ cutting: { ...POLICY, minPartMs: 1500, voicedRule: "share" } });
  await shared.call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await shared.call("a", { t: "speak", dictationId: "v1", port });
  silentThenSpeech(port);
  await shared.call("a", { t: "stopSpeaking", dictationId: "v1" });
  await tick();
  const commands = shared.hub.dictations.get("v1").commands;
  const cuts = commands.filter((c) => c.kind === "cut");
  const discards = commands.filter((c) => c.kind === "discard");
  assert.ok(discards.length >= 1, "the silence is discarded");
  assert.ok(cuts.every((c) => c.voiced !== false), "no silent part is cut for hearing");
  assert.ok(cuts.length >= 1, "the speech is cut and heard");
  const any = await setup({ cutting: { ...POLICY, minPartMs: 1500 } });
  await any.call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port2 = {};
  await any.call("a", { t: "speak", dictationId: "v1", port: port2 });
  silentThenSpeech(port2);
  await any.call("a", { t: "stopSpeaking", dictationId: "v1" });
  await tick();
  const anyCuts = any.hub.dictations.get("v1").commands.filter((c) => c.kind === "cut");
  assert.ok(anyCuts.some((c) => c.voiced === false), "by default silence is still cut and sent");
});

/** Silence (every sample within ±3), speech, silence, speech: what a voicedRule share run says. */
function silenceAndSpeech(port) {
  speakFor(port, 10_000, 3);
  speakFor(port, 3_000);
  speakFor(port, 9_000, 3);
  speakFor(port, 2_000);
  return (10_000 + 3_000 + 9_000 + 2_000) * 16;
}

/** The cuts and discards of a run, by part, each as its part, kind, range and why. */
function partsOf(commands) {
  const parts = new Map();
  for (const c of commands) if (c.kind === "cut" || c.kind === "discard") parts.set(c.part, c);
  return [...parts.values()].sort((a, b) => a.part - b.part);
}

// covers: REQ-SANCHAY-013
test("under voicedRule share every silent part's discard says its range and why, and the parts tile the capture", async () => {
  const { call, hub } = await setup({ cutting: { ...POLICY, minPartMs: 1500, voicedRule: "share" } });
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  const total = silenceAndSpeech(port);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(hub.dictations.get("v1").commands).reduce((sum, c) => sum + (c.length ?? 0), 0) === total);
  const parts = partsOf(hub.dictations.get("v1").commands);
  const discards = parts.filter((c) => c.kind === "discard");
  assert.ok(discards.length >= 2, "both stretches of silence are discarded");
  for (const d of discards) {
    assert.ok(Number.isSafeInteger(d.partStart) && Number.isSafeInteger(d.length) && d.length > 0, JSON.stringify(d));
    assert.ok(d.why === "silent" || (d.why === "short" && d.length < 4_000), JSON.stringify(d));
  }
  assert.ok(discards.filter((d) => d.why === "silent").length >= 2, "the silence is told as silent");
  // Parts 0, 1, 2, … with no number skipped, each starting where the one before ended.
  let next = 0;
  parts.forEach((c, i) => {
    assert.equal(c.part, i, "the part sequence has no hole");
    assert.equal(c.partStart, next, `part ${i} starts where part ${i - 1} ended: no gap, no overlap`);
    next = c.partStart + c.length;
  });
  assert.equal(next, total, "cut parts and discarded ranges cover every sample captured");
});

// covers: REQ-SANCHAY-013
test("after a reconnect a discard is sent again with the same range and why", async () => {
  const { call, hub } = await setup({ cutting: { ...POLICY, minPartMs: 1500, voicedRule: "share" } });
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port });
  silenceAndSpeech(port);
  await call("a", { t: "stopSpeaking", dictationId: "v1" });
  const record = hub.dictations.get("v1");
  const discardsOf = (commands) => commands.filter((c) => c.kind === "discard");
  await until(() => discardsOf(record.commands).length >= 2);
  await tick();
  const first = discardsOf(record.commands);
  const sentBefore = record.commands.length;
  const session = hub.sessions.at(-1);
  session.drop();
  session.back();
  // The fake hub never says a part is discarded, so the journal sends every discard again.
  await until(() => discardsOf(record.commands.slice(sentBefore)).length >= first.length);
  const again = discardsOf(record.commands.slice(sentBefore));
  assert.deepEqual(again, first, "the same parts, ranges and whys");
  assert.ok(again.every((d) => d.why === "silent" || d.why === "short"));
});

test("a speaking tab that goes (hidden into the cache, closed) is still told to stop its capture", async () => {
  const { call, tabs, gone, stateOf } = await setup();
  await call("a", { t: "attach", dictationId: "v1", role: "speaker" });
  await call("b", { t: "attach", dictationId: "v1", role: "viewer" });
  const port = {};
  await call("a", { t: "speak", dictationId: "v1", port, captureId: 7 });
  speakFor(port, 1_000);
  gone.get("a")();
  await until(() => stateOf("b", "v1")?.kind === "speakerGone");
  const stop = tabs.a.find((m) => m.t === "stopCapture");
  assert.ok(stop, "the page hears stopCapture, so its microphone is let go");
  assert.equal(stop.captureId, 7);
  assert.equal(stop.why, "gone");
});
