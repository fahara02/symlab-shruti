import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";
import { mergeSegment, segmentOf } from "../src/marks.js";
import { workerSettings } from "../src/settings.js";

// Ison 1.4's marks through a fake capture port: frames carry `segment`, marks come between them
// at the exact sample where the frame before ended (as Ison ends a frame at a mark).

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
}

/** A hub that takes every command and keeps what came, and can drop and restore its link. */
function fakeHub() {
  const hub = { dictations: new Map(), sessions: [], next: 1 };
  hub.connect = async (options) => {
    const id = options.hello.kind === "open" ? `d${hub.next++}` : options.hello.dictationId;
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: [], commands: [] });
    const record = hub.dictations.get(id);
    const session = {
      dictationId: id,
      lastSeq: 0,
      up: true,
      async send(command) {
        if (!session.up) throw new Error("disconnected");
        record.commands.push(command);
        return { kind: "taken" };
      },
      async sound(frame) {
        if (!session.up) throw new Error("disconnected");
        record.sound.push({ part: frame.part, partStart: frame.partStart, offset: frame.offset, length: frame.pcm.length });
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
  return hub;
}

async function setup({ segmentMarks, settings = {} } = {}) {
  const hub = fakeHub();
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const journal = new Journal(new MemoryStore(), { owner: "ann", key: async () => key }, { chunkSamples: 1_600 });
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting: POLICY,
    detector: {},
    journal,
    micLock: async () => () => {},
    tabGone: () => new Promise(() => {}),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {
        port.closed = true;
      };
    },
    now: () => Date.now(),
    ...(segmentMarks === undefined ? {} : { segmentMarks }),
    ...settings,
  });
  const inbox = [];
  coordinator.addTab("a", (message) => inbox.push(message));
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab("a", { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  const state = () => inbox.findLast((m) => m.t === "state" && m.dictationId === "v1")?.state;
  await call({ t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call({ t: "speak", dictationId: "v1", port });
  const record = () => hub.dictations.get("v1");
  return { hub, call, inbox, state, port, record, coordinator };
}

/**
 * Frames of loud "voice" (20 ms each) through the fake Ison port, `segment` on each (as Ison 1.4;
 * null leaves it out, as Ison 1.3). Returns the samples sent.
 */
function speakFor(port, ms, segment = 0, size = 6000) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i) % (size * 2 + 1)) - size;
    const frame = { type: "frame", pcm: pcm.buffer, samples: 320 };
    if (segment !== null) frame.segment = segment;
    port.onEvent(frame);
  }
  return (ms / 20) * 320;
}

/** The cuts and discards the hub got, by part. */
function partsOf(commands) {
  const parts = new Map();
  for (const c of commands) if (c.kind === "cut" || c.kind === "discard") parts.set(c.part, c);
  return [...parts.values()].sort((a, b) => a.part - b.part);
}

/** Every sound sample the hub got lies inside its part's cut, and every cut is whole. */
function soundFits(record) {
  const cuts = new Map(partsOf(record.commands).map((c) => [c.part, c]));
  const got = new Map();
  for (const s of record.sound) {
    const cut = cuts.get(s.part);
    if (!cut || s.partStart !== cut.partStart || s.offset + s.length > cut.length) return false;
    got.set(s.part, (got.get(s.part) ?? 0) + s.length);
  }
  return [...cuts.values()].every((c) => c.kind !== "cut" || got.get(c.part) === c.length);
}

// covers: REQ-ISON-001
test("a microphone lost mid-part cuts the open part at its sample, and the next part starts there and says why", async () => {
  const { call, port, record, state, inbox } = await setup();
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "micLost", atSample: before, segment: 1, why: "muted" });
  await tick();
  assert.equal(state().kind, "speaking");
  assert.equal(state().micLost, "muted", "the speaking state says the microphone is lost");
  assert.ok(inbox.some((m) => m.t === "mark" && m.mark.type === "micLost"), "the page hears the mark");
  const after = speakFor(port, 2_000, 1);
  await tick();
  assert.equal(state().micLost, undefined, "sound again: the microphone is back");
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 2 && soundFits(record()));
  const parts = partsOf(record().commands);
  assert.deepEqual(parts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, before],
    [1, before, after],
  ], "cut at the mark's sample: no part spans the loss, nothing padded");
  assert.equal(parts[0].segment, undefined);
  assert.deepEqual(parts[1].segment, { after: "micLost", why: "muted" });
  assert.ok(soundFits(record()), "every part's sound is its own");
});

// covers: REQ-ISON-002
test("a gap's samples get a part number never sent, and the next part starts after them", async () => {
  const { call, port, record, coordinator } = await setup();
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "gap", atSample: before, segment: 1, samples: 128, why: "dropped" });
  const after = speakFor(port, 2_000, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 2 && soundFits(record()));
  const parts = partsOf(record().commands);
  assert.deepEqual(parts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, before],
    [2, before + 128, after],
  ], "part 1 is the lost samples: never sent, so the hub reports it missing with its range");
  assert.deepEqual(parts[1].segment, { after: "gap", why: "dropped", samples: 128 });
  assert.ok(!record().sound.some((s) => s.part === 1), "no sound for the lost part: nothing padded");
  assert.equal(coordinator.stats.gapSamples, 128);
  assert.equal(coordinator.stats.partsSentSamples, before + after, "only captured samples are taken");
  // The next capture goes on after the lost part, on the same clock.
  const port2 = {};
  await call({ t: "speak", dictationId: "v1", port: port2 });
  speakFor(port2, 1_000);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 3);
  const last = partsOf(record().commands).at(-1);
  assert.deepEqual([last.part, last.partStart], [3, before + 128 + after]);
});

// covers: REQ-ISON-001, REQ-ISON-005
test("a device change with a new rate starts a part at its sample; forced processing shows until the next device", async () => {
  const { call, port, record, state, inbox } = await setup();
  port.onEvent({ type: "processing", atSample: 0, echoCancellation: true, noiseSuppression: false, autoGainControl: false });
  port.onEvent({ type: "processingForced", atSample: 0, which: "echoCancellation" });
  await tick();
  assert.deepEqual(state().processingForced, ["echoCancellation"], "never hidden: the state says it");
  const before = speakFor(port, 2_500);
  const from = { deviceId: "a", groupId: "g", label: "" };
  const to = { deviceId: "b", groupId: "h", label: "" };
  port.onEvent({ type: "deviceChange", atSample: before, segment: 1, from, to, sampleRate: 44_100 });
  port.onEvent({ type: "processing", atSample: before, echoCancellation: false, noiseSuppression: false, autoGainControl: false });
  await tick();
  assert.equal(state().processingForced, undefined, "the new device forces nothing");
  const after = speakFor(port, 3_000, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 2);
  const parts = partsOf(record().commands);
  assert.deepEqual(parts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, before],
    [1, before, after],
  ]);
  assert.deepEqual(parts[1].segment, { after: "deviceChange", sampleRate: 44_100 });
  const told = inbox.filter((m) => m.t === "mark").map((m) => m.mark.type);
  assert.deepEqual(told, ["processing", "processingForced", "deviceChange", "processing"]);
});

// covers: REQ-ISON-005
test("hints go to the page only and never cut", async () => {
  const { call, port, record, inbox } = await setup();
  const first = speakFor(port, 1_000);
  port.onEvent({ type: "hint", atSample: first, kind: "clipping" });
  port.onEvent({ type: "hint", atSample: first, kind: "tooQuiet" });
  port.onEvent({ type: "hint", atSample: first, kind: "noWakeLock" });
  const rest = speakFor(port, 2_000);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 1);
  await tick();
  const parts = partsOf(record().commands);
  assert.deepEqual(parts.map((c) => [c.part, c.partStart, c.length]), [[0, 0, first + rest]]);
  assert.equal(parts[0].segment, undefined);
  const hints = inbox.filter((m) => m.t === "mark" && m.mark.type === "hint").map((m) => m.mark.kind);
  assert.deepEqual(hints, ["clipping", "tooQuiet", "noWakeLock"]);
  assert.ok(record().commands.every((c) => !JSON.stringify(c).includes("clipping")), "nothing of a hint reaches the hub");
});

// covers: REQ-ISON-006
test("with Ison 1.3 (no segments, no marks) a track's end stops the capture as before; with 1.4 Ison's own end does", async () => {
  const old = await setup();
  speakFor(old.port, 1_000, null);
  old.port.onEvent({ type: "track", state: "ended" });
  await until(() => old.inbox.some((m) => m.t === "stopCapture"));
  assert.ok(old.inbox.some((m) => m.t === "stopCapture" && m.why === "stopped"));
  const marked = await setup();
  const before = speakFor(marked.port, 2_000);
  marked.port.onEvent({ type: "track", state: "ended" });
  marked.port.onEvent({ type: "micLost", atSample: before, segment: 1, why: "ended" });
  await tick();
  assert.ok(!marked.inbox.some((m) => m.t === "stopCapture"), "Ison 1.4 ends it, or waits for switchTrack");
  assert.equal(marked.state().micLost, "ended");
  marked.port.onEvent({ type: "end", samples: before });
  await until(() => marked.inbox.some((m) => m.t === "stopCapture"));
  await until(() => partsOf(marked.record().commands).length === 1);
  assert.deepEqual(partsOf(marked.record().commands).map((c) => [c.part, c.partStart, c.length]), [[0, 0, before]]);
});

// covers: REQ-ISON-003
test("segmentMarks false (older hubs) sends no segment, and still cuts at the mark and leaves a gap's part unsent", async () => {
  const { call, port, record } = await setup({ segmentMarks: false });
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "gap", atSample: before, segment: 1, samples: 320, why: "drift" });
  const after = speakFor(port, 2_000, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 2);
  const parts = partsOf(record().commands);
  assert.deepEqual(parts.map((c) => [c.part, c.partStart, c.length]), [
    [0, 0, before],
    [2, before + 320, after],
  ]);
  assert.ok(parts.every((c) => c.segment === undefined), "no segment for a hub that would refuse it");
});

// covers: REQ-ISON-004
test("a part discarded after a mark says its segment, and says it again after a reconnect", async () => {
  const { call, port, record, hub } = await setup();
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "micLost", atSample: before, segment: 1, why: "interrupted" });
  speakFor(port, 100, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  const discards = () => record().commands.filter((c) => c.kind === "discard");
  await until(() => discards().length === 1);
  const first = discards()[0];
  assert.deepEqual(first, { kind: "discard", part: 1, partStart: before, length: 1_600, why: "short", segment: { after: "micLost", why: "interrupted" } });
  const sentBefore = record().commands.length;
  const session = hub.sessions.at(-1);
  session.drop();
  session.back();
  await until(() => record().commands.slice(sentBefore).some((c) => c.kind === "discard"));
  assert.deepEqual(record().commands.slice(sentBefore).find((c) => c.kind === "discard"), first);
});

// covers: REQ-ISON-002
test("segment ends with no sample between them: a gap is never hidden, and two gaps add up", () => {
  const gap = segmentOf({ type: "gap", atSample: 0, segment: 1, samples: 10, why: "dropped" });
  const lost = segmentOf({ type: "micLost", atSample: 0, segment: 2, why: "suspended" });
  const change = segmentOf({ type: "deviceChange", atSample: 0, segment: 3, sampleRate: 8_000, from: {}, to: {} });
  assert.deepEqual(mergeSegment(lost, change), change);
  assert.deepEqual(mergeSegment(gap, lost), gap);
  assert.deepEqual(mergeSegment(gap, { ...gap, why: "drift" }), { after: "gap", why: "drift", samples: 20 });
  assert.deepEqual(segmentOf({ type: "micLost", atSample: 0, segment: 1, why: "not a word" }), { after: "micLost" });
});

/** The config a page's openShrutiBrowser sends its worker in `init`, through a fake dedicated worker. */
async function initConfig(options) {
  const sent = [];
  class FakeWorker {
    postMessage(message) {
      sent.push(message);
      const answer = message.t === "init" ? { t: "ready" } : { t: "reply", req: message.req, ok: true, value: null };
      setTimeout(() => this.onmessage?.({ data: answer }), 0);
    }
    terminate() {}
  }
  const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const locks = { request: (name, a, b) => Promise.resolve((typeof a === "function" ? a : b)({ name })) };
  Object.defineProperty(globalThis, "navigator", { value: { locks }, configurable: true });
  globalThis.Worker = FakeWorker;
  try {
    const { openShrutiBrowser } = await import("../index.js");
    const api = await openShrutiBrowser({ url: "http://hub", cutting: "engine", workerUrl: "worker.js", ...options });
    await api.close();
    return sent.find((m) => m.t === "init").config;
  } finally {
    delete globalThis.Worker;
    if (saved) Object.defineProperty(globalThis, "navigator", saved);
  }
}

// covers: REQ-ISON-008
test("the page's segmentMarks false reaches the worker, and a cut after a capture mark then carries no segment", async () => {
  const config = await initConfig({ segmentMarks: false, shedPreviewsAtBuffers: 6 });
  assert.equal(config.segmentMarks, false, "the worker is told");
  assert.equal(config.shedPreviewsAtBuffers, 6);
  const settings = workerSettings(config);
  assert.equal(settings.segmentMarks, false);
  assert.equal(settings.shedPreviewsAtBuffers, 6);
  assert.equal(workerSettings(await initConfig({})).segmentMarks, true, "on by default");
  const { call, port, record } = await setup({ settings: { segmentMarks: settings.segmentMarks } });
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "micLost", atSample: before, segment: 1, why: "muted" });
  speakFor(port, 2_000, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => partsOf(record().commands).length === 2);
  const parts = partsOf(record().commands);
  assert.equal(parts[1].partStart, before, "still cut at the mark");
  assert.ok(parts.every((c) => c.segment === undefined), "no segment");
});

// covers: REQ-SANCHAY-017
test("discardRanges false (hubs before 1.1.0-rc.8) sends a bare discard, live and again after a reconnect; on by default", async () => {
  const config = await initConfig({ discardRanges: false });
  assert.equal(config.discardRanges, false, "the worker is told");
  assert.equal(workerSettings(await initConfig({})).discardRanges, true, "on by default");
  const { call, port, record, hub } = await setup({ settings: { discardRanges: workerSettings(config).discardRanges } });
  const before = speakFor(port, 3_000);
  port.onEvent({ type: "micLost", atSample: before, segment: 1, why: "interrupted" });
  speakFor(port, 100, 1);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  const discards = () => record().commands.filter((c) => c.kind === "discard");
  await until(() => discards().length === 1);
  assert.deepEqual(discards()[0], { kind: "discard", part: 1 }, "the part only");
  const sentBefore = record().commands.length;
  hub.sessions.at(-1).drop();
  hub.sessions.at(-1).back();
  await until(() => record().commands.slice(sentBefore).some((c) => c.kind === "discard"));
  const again = record().commands.slice(sentBefore).filter((c) => c.kind === "discard");
  assert.ok(again.length > 0 && again.every((c) => c.part === 1 && Object.keys(c).length === 2), JSON.stringify(again));
});
