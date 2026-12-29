// Re-homes and reconnects against a hub that behaves like the real one: each part ends exactly
// once and in part order; an answer may be lost with the link while the hub took the command;
// events of a dropped link wait for its return; a dictation gone takes its undelivered events
// with it. Every run is driven by a seeded generator, so a failing seed runs again the same way.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
/**
 * Bounds of one seed: a run that does not settle (a replay that never ends, a send loop) fails
 * fast with "runaway" instead of growing. A seed sends a few thousand messages.
 */
const SENDS_MAX = 40_000;
const SEED_MS_MAX = 20_000;

/** A small seeded generator (mulberry32). */
function seeded(seed) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  next.int = (lo, hi) => lo + Math.floor(next() * (hi - lo + 1));
  next.chance = (p) => next() < p;
  return next;
}

/** A hub as the real one: in-order commits, a missing part reported after a short wait. */
function realisticHub(rand) {
  const hub = { dictations: new Map(), sessions: [], voicelessTaken: new Map(), sends: 0, runaway: false, wrongOrigins: [] };
  /** Counts a message the client sent; past the bound the hub stops taking any. */
  const count = () => {
    hub.sends += 1;
    if (hub.sends > SENDS_MAX) hub.runaway = true;
    if (hub.runaway) throw new Error("runaway");
  };
  const record = (id) => {
    if (!hub.dictations.has(id)) {
      hub.dictations.set(id, { sound: new Map(), cuts: new Map(), ended: new Map(), events: [], next: 0, gone: false, waitSince: null });
    }
    return hub.dictations.get(id);
  };
  const covered = (r, part) => {
    let end = 0;
    for (const [offset, length] of [...(r.sound.get(part) ?? new Map())].sort((a, b) => a[0] - b[0])) if (offset <= end) end = Math.max(end, offset + length);
    return end;
  };
  hub.covered = (id, part) => covered(record(id), part);
  const emit = (id, r, event) => {
    r.events.push({ ...event, seq: r.events.length + 1 });
    for (const s of hub.sessions) if (s.dictationId === id) s.deliver();
  };
  /** Commits ready parts in order; a part that never came is reported missing after a wait. */
  const commit = (id, r) => {
    if (r.gone) return;
    for (;;) {
      const cut = r.cuts.get(r.next);
      if (r.ended.has(r.next)) {
        r.next += 1;
        continue;
      }
      if (cut && cut.heard) {
        r.ended.set(r.next, "phrase");
        emit(id, r, { kind: "phrase", phrase: { part: r.next, start: cut.partStart, length: cut.length, text: "heard" } });
        r.next += 1;
        r.waitSince = null;
        continue;
      }
      if (cut || r.sound.has(r.next)) break;
      // Part r.next never came: later parts wait, then it is reported missing.
      const later = [...r.cuts.keys(), ...r.sound.keys()].filter((p) => p > r.next);
      if (later.length === 0) break;
      if (r.waitSince === null) {
        r.waitSince = Date.now();
        setTimeout(() => commit(id, r), 25);
        break;
      }
      if (Date.now() - r.waitSince < 20) break;
      const last = Math.min(...later) - 1;
      for (let p = r.next; p <= last; p++) r.ended.set(p, "missing");
      emit(id, r, { kind: "missing", missing: { part: r.next, last, from: 0, to: null } });
      r.next = last + 1;
      r.waitSince = null;
    }
  };
  const hearLater = (id, r, part) => {
    const cut = r.cuts.get(part);
    if (!cut || cut.hearing || covered(r, part) < cut.length) return;
    cut.hearing = true;
    // Parts are heard in parallel, so they finish in any order; they commit in part order.
    setTimeout(() => {
      cut.heard = true;
      commit(id, r);
    }, rand.int(0, 6));
  };
  hub.connect = async (options) => {
    const id = options.hello.dictationId;
    const r = record(id);
    if (r.gone) throw { refusal: { kind: "gone" } };
    const session = {
      dictationId: id,
      lastSeq: 0,
      delivered: options.hello.receivedSeq ?? 0,
      up: true,
      options,
      /** Sends the events this link has not had (none while it is down). */
      deliver() {
        if (!session.up || session.closed) return;
        setTimeout(() => {
          while (session.up && !session.closed && session.delivered < r.events.length) {
            const event = r.events[session.delivered];
            session.delivered += 1;
            options.onMessage({ kind: "event", event });
          }
        }, 0);
      },
      /** The hub took it; its answer comes back only if the link is still up. */
      async answer(value) {
        await sleep(rand.int(0, 2));
        if (!session.up) throw new Error("disconnected");
        return value;
      },
      async send(command) {
        const answer = await session.take(command);
        // A part without a voice ends for the client once it has the hub's "taken": counted heard.
        if (command.kind === "cut" && command.voiced === false) hub.voicelessTaken.set(`${id}/${command.part}`, command.length);
        return answer;
      },
      async take(command) {
        count();
        if (!session.up || r.gone) throw new Error("disconnected");
        if (command.kind === "cut") {
          // A moved part names an earlier dictation; the first dictation's parts were never moved.
          const from = command.rehomedFrom;
          const order = (name) => (name === "first" ? 0 : Number(name.slice(4)));
          if (from && (id === "first" || order(from.dictationId) >= order(id))) hub.wrongOrigins.push(`${id}/${command.part} from ${from.dictationId}`);
          if (r.cuts.has(command.part) || r.ended.has(command.part)) return session.answer({ kind: "alreadyHad" });
          r.cuts.set(command.part, { partStart: command.partStart, length: command.length, voiced: command.voiced });
          hearLater(id, r, command.part);
        } else if (command.kind === "discard") {
          if (r.ended.has(command.part)) return session.answer({ kind: "alreadyHad" });
          r.ended.set(command.part, "discarded");
          r.cuts.delete(command.part);
          emit(id, r, { kind: "discarded", part: command.part });
          commit(id, r);
        }
        return session.answer({ kind: "taken" });
      },
      async sound({ part, offset, pcm }) {
        count();
        if (!session.up || r.gone) throw new Error("disconnected");
        if (r.ended.has(part)) return session.answer({ kind: "alreadyHad" });
        const expected = covered(r, part);
        if (offset > expected) return session.answer({ kind: "refused", why: { kind: "gap", expected } });
        const got = r.sound.get(part) ?? new Map();
        got.set(offset, Math.max(got.get(offset) ?? 0, pcm.length));
        r.sound.set(part, got);
        hearLater(id, r, part);
        return session.answer({ kind: "taken" });
      },
      async sync() {},
      async close() {
        session.up = false;
        session.closed = true;
      },
      drop() {
        if (session.closed) return;
        session.up = false;
        options.onState("reconnecting");
      },
      back() {
        if (session.closed) return;
        session.up = true;
        options.onState("open");
        session.deliver();
      },
      /** The link comes back to a dictation that ended meanwhile: the hello is refused. */
      refusedGone() {
        if (session.closed) return;
        // The client's link ends with the refusal: it never comes back, nor do its events.
        session.closed = true;
        session.up = false;
        r.gone = true;
        options.onState("connecting");
        options.onState("closed");
        options.onMessage({ kind: "refusal", refusal: { kind: "gone" } });
      },
      /** A laggard of a replaced link hands over what it still had. */
      flushLate() {
        for (let i = session.delivered; i < r.events.length; i++) options.onMessage({ kind: "event", event: r.events[i] });
      },
    };
    hub.sessions.push(session);
    options.onState("open");
    options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: r.events.length, nextPart: r.next });
    session.deliver();
    return session;
  };
  return hub;
}

async function setup(rand, { lookBackMs }) {
  const hub = realisticHub(rand);
  const store = new MemoryStore();
  const dropped = [];
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const journal = new Journal(store, { owner: "ann", key: async () => key, bytesMax: 50_000_000, ageMaxMs: 3_600_000 }, { onDropped: (d) => dropped.push(d), chunkSamples: 1_600 });
  let homes = 0;
  const phrases = new Map(); // `${dictationId}/${part}` -> length, as the tab saw them
  const inbox = [];
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting: { ...POLICY, lookBackMs },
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
    if (message.t === "goneWanted") {
      // The host makes the dictation in its place; that takes a while, speech goes on.
      homes += 1;
      const newId = `home${homes}`;
      setTimeout(() => coordinator.fromTab("a", { t: "gone", ask: message.ask, dictationId: newId }), rand.int(0, 8));
    }
    if (message.t === "message" && message.message.kind === "event") {
      const event = message.message.event;
      if (event.kind === "phrase") {
        const id = `${message.dictationId}/${event.phrase.part}`;
        assert.ok(!phrases.has(id), `a phrase once per part (${id})`);
        phrases.set(id, event.phrase.length);
      }
    }
  });
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab("a", { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  return { hub, store, journal, coordinator, call, phrases, dropped, inbox };
}

/** One 20 ms frame: a voice (loud) or the room (quiet). */
function frame(port, loud, n) {
  const size = loud ? 6000 : 30;
  const pcm = new Int16Array(320);
  for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + n) % (size * 2 + 1)) - size;
  port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320 });
}

/**
 * About 50 s of speech, voice and pauses mixed (parts with and without a voice, cuts at pauses
 * and at the hard limit), with one to three outages at seeded moments: while a part is open or
 * its cut is being written, short or long, each a plain reconnect or a re-home (the dictation
 * ended meanwhile, its undelivered events lost), sometimes with the old link's laggard events
 * arriving after the re-home. Two or three re-homes in a row happen too.
 */
async function scenario(seed) {
  const rand = seeded(seed);
  const t = await setup(rand, { lookBackMs: rand.chance(0.5) ? 300 : 0 });
  const { coordinator, call, hub } = t;
  await call({ t: "attach", dictationId: "first", role: "speaker" });
  const port = {};
  await call({ t: "speak", dictationId: "first", port });
  const dictation = () => [...coordinator.dictations.values()][0];
  // A plan of segments: voice of 1–6 s, pauses of 0.1–1.5 s, sometimes a long room-only stretch.
  const plan = [];
  for (let i = 0; i < 14; i++) {
    plan.push({ loud: true, frames: rand.int(50, 300) });
    plan.push({ loud: false, frames: rand.chance(0.15) ? rand.int(250, 400) : rand.int(5, 75) });
  }
  plan.push({ loud: true, frames: 100 });
  const totalFrames = plan.reduce((sum, s) => sum + s.frames, 0);
  // Outages: 1–3 of them, each gone (re-home) or a plain reconnect.
  const outages = [];
  const count = rand.int(1, 3);
  for (let i = 0; i < count; i++) {
    const at = rand.int(20, totalFrames - 200);
    outages.push({ at, length: rand.int(5, 400), gone: rand.chance(0.7), late: rand.chance(0.5) });
  }
  outages.sort((a, b) => a.at - b.at);
  let n = 0;
  let down = null;
  for (const segment of plan) {
    for (let i = 0; i < segment.frames; i++, n++) {
      frame(port, segment.loud, n);
      if (!down && outages.length > 0 && n >= outages[0].at) {
        down = outages.shift();
        down.until = n + down.length;
        down.session = dictation().session;
        down.session?.drop();
      } else if (down && n >= down.until) {
        const was = down;
        down = null;
        if (!was.session || was.session !== dictation().session) continue;
        if (was.gone) {
          was.session.refusedGone();
          // A laggard of the old link may still hand over events after the re-home: ignored.
          if (was.late) {
            const old = was.session.dictationId;
            const after = async () => {
              while (coordinator.dictations.has(old)) await sleep(1);
              await sleep(rand.int(0, 20));
              was.session.flushLate();
            };
            after();
          }
        } else was.session.back();
      }
      if (rand.chance(0.04)) await sleep(rand.int(0, 2));
      if (hub.runaway) break;
    }
  }
  // The last outage ends before the speaker stops.
  if (down && down.session === dictation().session) {
    if (down.gone) down.session.refusedGone();
    else down.session.back();
  }
  const d = dictation();
  const began = Date.now();
  const settle = async (ready, ms = 8_000) => {
    for (let waited = 0; waited < ms && !hub.runaway && Date.now() - began < SEED_MS_MAX && !(await ready()); waited += 10) await sleep(10);
  };
  await settle(() => !d.resyncing && !d.rehoming && d.link === "open");
  await call({ t: "stopSpeaking", dictationId: d.id });
  // Every part of the dictation now ends at the hub; the device's rows must all go.
  await settle(async () => (await t.journal.kept()).length === 0);
  await t.journal.queue;
  return { t, d, totalSamples: totalFrames * 320, hub };
}

async function check(seed) {
  const { t, d, totalSamples, hub } = await scenario(seed);
  assert.ok(!hub.runaway, `seed ${seed}: runaway, more than ${SENDS_MAX} messages sent`);
  assert.deepEqual(hub.wrongOrigins, [], `seed ${seed}: a cut named a dictation that is not earlier`);
  const rows = await t.store.list();
  const left = rows.map((r) => `${r.dictationId}/${r.part}@${r.offset}:${r.kind}`);
  assert.deepEqual(left, [], `seed ${seed}: rows left in the journal: ${left.join(", ")}`);
  assert.deepEqual(await t.journal.locked(() => t.journal.meta()), [], `seed ${seed}: the metadata index is empty`);
  assert.deepEqual(t.dropped, [], `seed ${seed}: nothing dropped`);
  // Every sample is heard exactly once: the parts that ended for the client (a phrase it was
  // given, or a voiceless cut the hub took) add up to every sample sent.
  const ended = new Map([...hub.voicelessTaken, ...t.phrases]);
  const heard = [...ended.values()].reduce((sum, length) => sum + length, 0);
  const sent = t.coordinator.stats.partsSentSamples;
  assert.ok(sent > totalSamples - 4_000 && sent <= totalSamples, `seed ${seed}: sent ${sent} of ${totalSamples}`);
  assert.equal(heard, sent, `seed ${seed}: heard ${heard} samples, sent ${sent}`);
  return d;
}

const RUNS = Number(process.env.REHOME_RUNS ?? 50);
const FIRST = Number(process.env.REHOME_SEED ?? 1);

test(`re-homes and reconnects at seeded moments leave no row and lose or repeat no sample (${RUNS} seeds)`, async () => {
  const failures = [];
  for (let seed = FIRST; seed < FIRST + RUNS; seed++) {
    try {
      await check(seed);
    } catch (error) {
      failures.push(String(error.stack ?? error).slice(0, 1500));
    }
  }
  assert.deepEqual(failures, [], `${failures.length} of ${RUNS} seeds failed`);
});
