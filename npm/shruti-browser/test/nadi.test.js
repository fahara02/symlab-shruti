// Nadi on the device: the dictation's traceparent in its hellos and the speaker's stats reports,
// each only when the app turns it on, against a fake hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { DeviceStats, isTraceparent, mintTraceparent } from "../src/nadi.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };

async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
}

/** A fake hub that hears every voiced cut and keeps every hello and command. */
function fakeHub() {
  const hub = { hellos: [], commands: [] };
  hub.connect = async (options) => {
    hub.hellos.push(options.hello);
    const id = options.hello.dictationId ?? "d1";
    const session = {
      dictationId: id,
      lastSeq: 0,
      async send(command) {
        hub.commands.push(command);
        if (command.kind === "cut" && command.voiced !== false) {
          const phrase = { part: command.part, start: command.partStart, length: command.length, text: "heard" };
          setTimeout(() => options.onMessage({ kind: "event", event: { seq: 0, kind: "phrase", phrase } }), 1);
        }
        return { kind: "taken" };
      },
      async sound() {
        return { kind: "taken" };
      },
      async sync() {},
      async close() {},
    };
    options.onState("open");
    options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: 0 });
    return session;
  };
  return hub;
}

function setup(nadi) {
  const hub = fakeHub();
  const timers = [];
  let clock = 1_000;
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting: POLICY,
    detector: {},
    journal: null,
    micLock: async () => () => {},
    tabGone: () => new Promise(() => {}),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {};
    },
    now: () => clock,
    every: (ms, work) => {
      timers.push({ ms, work });
      return timers.length;
    },
    cancelEvery: () => {},
    ...(nadi ? { nadi } : {}),
  });
  coordinator.addTab("a", () => {});
  const call = (message) => coordinator.request("a", message);
  const advance = (ms) => {
    clock += ms;
  };
  return { hub, timers, call, advance };
}

function speakFor(port, ms) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i) % 12_001) - 6_000;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
  }
}

// covers: REQ-NADI-009
test("a traceparent is minted in the W3C form, never with an all-zero id", () => {
  for (let i = 0; i < 50; i++) assert.ok(isTraceparent(mintTraceparent()));
  let calls = 0;
  const zerosFirst = (bytes) => {
    calls += 1;
    if (calls > 1) bytes.fill(7);
    return bytes;
  };
  const minted = mintTraceparent(zerosFirst);
  assert.ok(isTraceparent(minted), minted);
  assert.ok(!isTraceparent("00-00000000000000000000000000000000-00f067aa0ba902b7-01"));
  assert.ok(!isTraceparent("00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01"));
});

// covers: REQ-NADI-009
test("with nadi.traceparent every hello of a dictation carries the same traceparent; without it none", async () => {
  const traced = setup({ traceparent: true });
  await traced.call({ t: "attach", dictationId: "v1", role: "editor" });
  await traced.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.equal(traced.hub.hellos.length, 2, "the session was raised to the speaker");
  const [first, second] = traced.hub.hellos.map((hello) => hello.traceparent);
  assert.ok(isTraceparent(first));
  assert.equal(second, first);
  const plain = setup();
  await plain.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.equal(plain.hub.hellos[0].traceparent, undefined);
});

// covers: REQ-NADI-010
test("the device's stats count since the last report, with seq rising", () => {
  let now = 0;
  const stats = new DeviceStats(() => now);
  stats.clicked();
  now = 180;
  stats.frame();
  stats.frame();
  stats.discard("silent", 16_000);
  stats.discard("short", 1_000);
  stats.backOnline();
  now = 1_180;
  stats.resumed(48_000);
  stats.page({ longTasks: 2, longTaskMaxMs: 120.4, heapBytes: 41_000_000 });
  const first = stats.report({ keptParts: 2, keptBytes: 64_000, quota: "ok" });
  assert.deepEqual(first, {
    kind: "stats", seq: 1, final: false, keptParts: 2, keptBytes: 64_000, quota: "ok", silentSamples: 16_000,
    discarded: { silent: 1, short: 1 }, longTasks: 2, longTaskMaxMs: 120, reconnects: 1, resumedMs: [1_000],
    clickToFirstFrameMs: 180, heapBytes: 41_000_000, catchUpPermille: 3_000,
  });
  stats.stopped();
  now = 1_500;
  assert.ok(stats.drained());
  assert.ok(!stats.drained(), "once per stop");
  const second = stats.report({ final: true, quota: "nonsense" });
  assert.equal(second.seq, 2);
  assert.equal(second.stopToDrainedMs, 320);
  assert.equal(second.quota, "unknown");
  assert.deepEqual([second.longTasks, second.reconnects, second.silentSamples, second.clickToFirstFrameMs], [0, 0, 0, undefined]);
});

// covers: REQ-NADI-010
test("with nadi.stats the speaker reports every 30 s and once at stop; without it never", async () => {
  const { hub, timers, call, advance } = setup({ stats: true });
  await call({ t: "attach", dictationId: "v1", role: "speaker" });
  const port = {};
  await call({ t: "speak", dictationId: "v1", port });
  advance(150);
  speakFor(port, 9_000);
  await call({ t: "pageStats", longTasks: 3, longTaskMaxMs: 80, heapBytes: 1_000 });
  const timer = timers.find((each) => each.ms === 30_000);
  assert.ok(timer, "a 30 s report is scheduled");
  await timer.work();
  await until(() => hub.commands.some((c) => c.kind === "stats"));
  const first = hub.commands.find((c) => c.kind === "stats");
  assert.equal(first.seq, 1);
  assert.equal(first.final, false);
  assert.equal(first.clickToFirstFrameMs, 150);
  assert.equal(first.longTasks, 3);
  assert.equal(first.heapBytes, 1_000);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => hub.commands.filter((c) => c.kind === "stats").length === 2);
  const last = hub.commands.filter((c) => c.kind === "stats")[1];
  assert.equal(last.seq, 2);
  assert.equal(last.final, true);
  assert.equal(typeof last.stopToDrainedMs, "number");

  const plain = setup();
  await plain.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const quiet = {};
  await plain.call({ t: "speak", dictationId: "v1", port: quiet });
  speakFor(quiet, 9_000);
  await plain.call({ t: "stopSpeaking", dictationId: "v1" });
  await new Promise((resolve) => setTimeout(resolve, 50));
  assert.ok(!plain.hub.commands.some((c) => c.kind === "stats"));
  assert.ok(!plain.timers.some((each) => each.ms === 30_000));
});
