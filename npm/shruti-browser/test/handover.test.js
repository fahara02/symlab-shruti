// The speaker handed between workers and devices (handover.js): with a worker per tab (no
// SharedWorker) sharing one device journal and one set of Web Locks, and across two devices that
// share only the hub. Nothing is lost on the way, and no part number is written by two speakers.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";
import { LockManager } from "../../shruti-maya/src/locks.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
/** With a look-back: the last 300 ms of a capture wait on the device before they are sent. */
const LOOK_BACK = { ...POLICY, lookBackMs: 300 };
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(ready, ms = 5_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await sleep(10);
}

/**
 * A hub that keeps one speaker per dictation, as shruti-server does under `takeover =
 * "explicit"`: a second speaker is refused (`speakerPresent`) unless it asks to take over; then
 * the first one's session is closed as `replaced`. Its welcome says where a speaker goes on (the
 * part after every part seen, the sample after all sound). A part left without its cut is cut at
 * what arrived once a later part is cut (the hub's own cut of a quiet part). It notes which
 * device wrote each part, so a part written by two is seen.
 */
function speakerHub() {
  const hub = { dictations: new Map(), stalled: new Set() };
  const record = (id) => {
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: new Map(), cuts: new Map(), ended: new Map(), writers: new Map(), speaker: null, sessions: new Set(), events: 0, log: [] });
    return hub.dictations.get(id);
  };
  const covered = (r, part) => {
    let end = 0;
    for (const [offset, length] of [...(r.sound.get(part)?.got ?? new Map())].sort((a, b) => a[0] - b[0])) if (offset <= end) end = Math.max(end, offset + length);
    return end;
  };
  const next = (r) => {
    const parts = [...r.sound.keys(), ...r.cuts.keys(), ...r.ended.keys()];
    const part = parts.length === 0 ? 0 : Math.max(...parts) + 1;
    let start = 0;
    for (const [p, s] of r.sound) start = Math.max(start, s.partStart + covered(r, p));
    for (const c of r.cuts.values()) start = Math.max(start, c.partStart + c.length);
    return { part, start };
  };
  /** Sends a session the events it has not had, in order (a new session: those after its receivedSeq). */
  const deliver = (s, r) => {
    while (s.up && !s.quiet && s.lastSeq < r.log.length) {
      const event = r.log[s.lastSeq];
      s.lastSeq += 1;
      s.options.onMessage({ kind: "event", event });
    }
  };
  const emit = (r, event) => {
    r.events += 1;
    r.log.push({ seq: r.events, ...event });
    // A `quiet` session (its worker about to die) hears no more events.
    for (const s of r.sessions) setTimeout(() => deliver(s, r), 1);
  };
  const hear = (r, part) => {
    const cut = r.cuts.get(part);
    if (!cut || r.ended.has(part) || covered(r, part) < cut.length) return;
    r.ended.set(part, cut.length);
    emit(r, { kind: "phrase", phrase: { part, start: cut.partStart, length: cut.length, text: "heard" } });
  };
  const wrote = (r, part, device) => {
    const set = r.writers.get(part) ?? new Set();
    set.add(device);
    r.writers.set(part, set);
  };
  hub.connect = async (options) => {
    const { hello, device } = options;
    const id = hello.dictationId;
    const r = record(id);
    if (hello.role === "speaker" && r.speaker?.up && hub.leads && r.speaker.options.hello.handsOver && hello.takeOver) {
      // As shruti-server with a speaker that hands over: it is told so, and this welcome waits
      // until it has left.
      const old = r.speaker;
      hub.toldHandingOver = (hub.toldHandingOver ?? 0) + 1;
      const left = new Promise((resolve) => (old.onLeave = resolve));
      old.options.onMessage({ kind: "handingOver", waitMs: 1_500 });
      await left;
    }
    if (hello.role === "speaker" && r.speaker?.up) {
      if (!hello.takeOver) throw { refusal: { kind: "speakerPresent" } };
      const old = r.speaker;
      old.up = false;
      r.sessions.delete(old);
      old.options.onMessage({ kind: "closed", reason: "replaced" });
      old.options.onState("closed");
    }
    const session = {
      dictationId: id,
      lastSeq: Math.min(hello.receivedSeq ?? 0, r.log.length),
      up: true,
      options,
      device,
      gate(kind) {
        if (!session.up) throw new Error("disconnected");
        if (hub.stalled.has(device)) return new Promise(() => {});
        return ["sound", "cut", "discard", "pause", "unpause"].includes(kind) && r.speaker !== session ? { kind: "notAllowed" } : null;
      },
      async send(command) {
        const refused = await session.gate(command.kind);
        if (refused) return refused;
        if (command.kind === "cut") {
          if (r.cuts.has(command.part) || r.ended.has(command.part)) return { kind: "alreadyHad" };
          wrote(r, command.part, device);
          r.cuts.set(command.part, { partStart: command.partStart, length: command.length });
          // A part before it with sound and no cut is cut at what arrived (the hub's own cut).
          for (const [part, s] of r.sound) {
            if (part >= command.part || r.cuts.has(part)) continue;
            r.cuts.set(part, { partStart: s.partStart, length: covered(r, part) });
            r.hubCuts = (r.hubCuts ?? 0) + 1;
          }
          for (const part of [...r.cuts.keys()].sort((a, b) => a - b)) hear(r, part);
        } else if (command.kind === "discard") {
          if (r.ended.has(command.part)) return { kind: "alreadyHad" };
          wrote(r, command.part, device);
          r.ended.set(command.part, 0);
          r.sound.delete(command.part);
          emit(r, { kind: "discarded", part: command.part, partStart: command.partStart, length: command.length, why: command.why });
        }
        return { kind: "taken" };
      },
      async sound({ part, partStart, offset, pcm }) {
        const refused = await session.gate("sound");
        if (refused) return refused;
        if (r.ended.has(part)) return { kind: "alreadyHad" };
        wrote(r, part, device);
        const s = r.sound.get(part) ?? { partStart, got: new Map() };
        s.got.set(offset, Math.max(s.got.get(offset) ?? 0, pcm.length));
        r.sound.set(part, s);
        hear(r, part);
        return { kind: "taken" };
      },
      async sync() {},
      async close() {
        session.up = false;
        r.sessions.delete(session);
        if (r.speaker === session) r.speaker = null;
        session.onLeave?.();
      },
    };
    r.sessions.add(session);
    if (hello.role === "speaker") r.speaker = session;
    options.onState("open");
    const at = next(r);
    options.onMessage({ kind: "welcome", dictationId: id, role: hello.role, latestSeq: r.log.length, nextPart: at.part, nextPartStart: at.start });
    setTimeout(() => deliver(session, r), 1);
    return session;
  };
  hub.covered = covered;
  return hub;
}

/** One browser profile: its journal store and its Web Locks. */
async function browser(name) {
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  return { name, store: new MemoryStore(), locks: new LockManager(), key, workers: 0 };
}

/** A worker of a browser (one per tab where there is no SharedWorker), hosting a Coordinator. */
function worker(hub, profile, tabName, cutting = POLICY) {
  const label = `${profile.name}-w${(profile.workers += 1)}`;
  const locks = profile.locks.client(label);
  const journal = new Journal(profile.store, { owner: "ann", key: async () => profile.key }, { chunkSamples: 1_600 });
  const sessions = [];
  let dead = false;
  const exclusive = (name, steal, lost) =>
    new Promise((resolve, reject) => {
      locks
        .request(name, steal ? { steal: true } : { ifAvailable: true }, (lock) => {
          if (!lock) {
            reject(new Error("held"));
            return undefined;
          }
          return new Promise((release) => resolve(release));
        })
        .catch(() => lost?.());
    });
  const gone = new Map();
  const coordinator = new Coordinator({
    connect: async (options) => {
      if (dead) throw new Error("dead");
      const guarded = { ...options, device: profile.name, onMessage: (m) => !dead && options.onMessage(m), onState: (s) => !dead && options.onState(s) };
      const session = await hub.connect(guarded);
      sessions.push(session);
      return session;
    },
    url: "http://hub",
    transport: "ws",
    cutting,
    detector: {},
    journal,
    micLock: (steal, source, lost) => exclusive(`mic:${source}`, steal, lost),
    speakerLock: (id, steal, lost) => exclusive(`speaker:${id}`, steal, lost),
    watchSpeaker: (id) => locks.request(`speaker:${id}`, () => undefined),
    speakerHeld: async (id) => (await locks.query()).held.some((lock) => lock.name === `speaker:${id}`),
    writerLock: (id) => new Promise((resolve, reject) => locks.request(`writer:${id}`, () => new Promise((release) => resolve(release))).catch(reject)),
    tabGone: (tabId) => new Promise((resolve) => gone.set(tabId, resolve)),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {
        port.closed = true;
      };
    },
    now: () => Date.now(),
  });
  const inbox = [];
  coordinator.addTab(tabName, (message) => inbox.push(message));
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab(tabName, { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  const state = (id = "v1") => inbox.findLast((m) => m.t === "state" && m.dictationId === id)?.state?.kind;
  const states = (id = "v1") => inbox.filter((m) => m.t === "state" && m.dictationId === id).map((m) => m.state.kind);
  /** The worker dies with its page: locks and connections go, nothing more of it runs. */
  const kill = () => {
    dead = true;
    for (const s of sessions) s.close();
    profile.locks.dropClient(label);
  };
  return { coordinator, journal, call, state, states, inbox, kill, store: profile.store };
}

/** Loud "voice" frames (20 ms each) into a fake Ison port; resolves after `ms` of them, a frame each tick. */
let voiceAt = 0;
function voice(port, ms) {
  let samples = 0;
  for (let i = 0; i < ms / 20 && port.onEvent; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + voiceAt) % 12_001) - 6_000;
    voiceAt += 1;
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
    samples += 320;
  }
  return samples;
}

/** Every part the hub ended, each written by one device only, and their samples in all. */
function ledger(hub, id = "v1") {
  const r = hub.dictations.get(id);
  const shared = [...r.writers].filter(([, set]) => set.size > 1).map(([part]) => part);
  const heard = [...r.ended.values()].reduce((a, b) => a + b, 0);
  return { r, shared, heard, parts: [...r.ended.keys()].sort((a, b) => a - b) };
}

test("no SharedWorker: a takeover leaves the old tab replaced, the new speaker numbers after it, and the rows the closed speaker left are sent by the tab still there", async () => {
  const hub = speakerHub();
  const profile = await browser("device");
  const a = worker(hub, profile, "a");
  await a.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await a.call({ t: "speak", dictationId: "v1", port: portA });
  let captured = voice(portA, 3_000);
  // B, a tab with its own worker, attaches as the speaker: the hub has one, so B shows speakerElsewhere.
  const b = worker(hub, profile, "b");
  await b.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.equal(b.state(), "speakerElsewhere");
  await assert.rejects(b.call({ t: "speak", dictationId: "v1", port: {} }), { code: "speakerElsewhere" }, "a plain speak beside the speaker is refused");
  // B takes over: A shows replaced, and stays so while B speaks (the lock being free a moment is not B gone).
  const portB = {};
  await b.call({ t: "speak", dictationId: "v1", port: portB, steal: true });
  await until(() => a.state() === "replaced");
  assert.equal(a.state(), "replaced");
  captured += voice(portB, 2_000);
  await sleep(500);
  assert.equal(a.state(), "replaced", `A after the takeover: ${a.states().slice(-4).join(", ")}`);
  // B's tab closes while the hub hears nothing more from it (its worker dies with sends unanswered).
  hub.stalled.add("device");
  const leaving = b.call({ t: "leave", dictationId: "v1" });
  await sleep(100);
  hub.stalled.delete("device");
  b.kill();
  leaving.catch(() => {});
  await until(() => a.state() === "speakerGone");
  assert.equal(a.state(), "speakerGone", "when the speaker tab goes, the other shows speakerGone");
  // A's worker sends the rows B left; the hub ends every part, each written once.
  await until(async () => ledger(hub).heard === captured && profile.store.rows.size === 0, 8_000);
  const { shared, heard, parts } = ledger(hub);
  assert.deepEqual(shared, [], "no part number written by two speakers");
  assert.equal(heard, captured, `every sample heard once (parts ${parts.join(", ")})`);
  assert.equal(profile.store.rows.size, 0, "no row left on the device");
});

test("a second device: a plain speak is refused, a takeover leaves the first device replaced, its parts go on after the hub's, and no row is stranded", async () => {
  const hub = speakerHub();
  const one = worker(hub, await browser("one"), "a");
  const two = worker(hub, await browser("two"), "b");
  await one.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await one.call({ t: "speak", dictationId: "v1", port: portA });
  let captured = voice(portA, 3_000);
  // The first device's sound has reached the hub; only its cut is still to come when the other
  // takes over. (Sound still on its way at that moment cannot reach the hub from the device it
  // replaced: the hub ends that part at what arrived.)
  await sleep(200);
  await two.call({ t: "attach", dictationId: "v1", role: "speaker" });
  assert.equal(two.state(), "speakerElsewhere");
  await assert.rejects(two.call({ t: "speak", dictationId: "v1", port: {} }), { code: "speakerElsewhere" }, "a plain speak on the second device is refused");
  const portB = {};
  await two.call({ t: "speak", dictationId: "v1", port: portB, steal: true });
  await until(() => one.state() === "replaced");
  captured += voice(portB, 2_000);
  await sleep(400);
  assert.equal(one.state(), "replaced", `the first device after the takeover: ${one.states().slice(-4).join(", ")}`);
  await two.call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => ledger(hub).heard === captured && one.store.rows.size === 0 && two.store.rows.size === 0);
  const { shared, heard, parts } = ledger(hub);
  assert.deepEqual(shared, [], "no part number written by both devices");
  assert.equal(heard, captured, `every sample heard once (parts ${parts.join(", ")})`);
  assert.equal(one.store.rows.size, 0, "no row left on the first device (it saw its parts end)");
  assert.equal(two.store.rows.size, 0, "no row left on the second device");
});

test("no SharedWorker: rows a closed speaker tab left of parts the hub already finished go from the device", async () => {
  const hub = speakerHub();
  const profile = await browser("device");
  const a = worker(hub, profile, "a");
  await a.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await a.call({ t: "speak", dictationId: "v1", port: portA });
  let captured = voice(portA, 1_000);
  const b = worker(hub, profile, "b");
  await b.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portB = {};
  await b.call({ t: "speak", dictationId: "v1", port: portB, steal: true });
  captured += voice(portB, 2_000);
  await sleep(300);
  // B's tab closes after the hub took and heard all it sent; its worker dies before it saw that.
  const r = hub.dictations.get("v1");
  for (const s of r.sessions) if (s.options.hello.role === "speaker") s.quiet = true;
  await b.call({ t: "leave", dictationId: "v1" });
  b.kill();
  await until(() => a.state() === "speakerGone");
  await until(() => ledger(hub).heard === captured && profile.store.rows.size === 0);
  assert.equal(ledger(hub).heard, captured, "every sample heard once");
  assert.equal(profile.store.rows.size, 0, "no row left on the device");
});

// covers: REQ-SANCHAY-015
test("a second device takes over from one that hands over: everything the first captured, its look-back too, is heard once, before the second is welcomed", async () => {
  const hub = speakerHub();
  hub.leads = true;
  const one = worker(hub, await browser("one"), "a", LOOK_BACK);
  const two = worker(hub, await browser("two"), "b", LOOK_BACK);
  await one.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portA = {};
  await one.call({ t: "speak", dictationId: "v1", port: portA });
  let captured = voice(portA, 3_000);
  await two.call({ t: "attach", dictationId: "v1", role: "speaker" });
  const portB = {};
  await two.call({ t: "speak", dictationId: "v1", port: portB, steal: true });
  assert.equal(hub.toldHandingOver, 1, "the speaker taken over was told to hand over");
  assert.equal(one.state(), "replaced", `the first device: ${one.states().slice(-4).join(", ")}`);
  // Before the second device was welcomed, the hub had the first one's whole part, cut by it.
  const r = hub.dictations.get("v1");
  assert.equal(r.hubCuts ?? 0, 0, "no part cut at what arrived");
  captured += voice(portB, 2_000);
  await two.call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => ledger(hub).heard === captured && one.store.rows.size === 0 && two.store.rows.size === 0);
  const { shared, heard, parts } = ledger(hub);
  assert.deepEqual(shared, [], "no part number written by both devices");
  assert.equal(heard, captured, `every sample heard once (parts ${parts.join(", ")})`);
  assert.equal(one.store.rows.size, 0, "no row left on the first device");
  assert.equal(two.store.rows.size, 0, "no row left on the second device");
});
