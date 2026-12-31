// The reconnect schedule and the WebSocket's ways of failing, against a scripted WebSocket (no
// server): a pause that stays capped, an `online` event that connects at once, and a socket that
// fires only `error` (Node.js 22, a drop during the handshake) still counted as closed, once.

import { test, beforeEach, afterEach } from "node:test";
import assert from "node:assert/strict";
import { connect, reconnectPauseMs } from "../index.js";

/** Scripted sockets: `plan` says what each new socket does. */
let sockets;
let plan;
const RealWebSocket = globalThis.WebSocket;

class ScriptedSocket {
  constructor(url, protocols) {
    this.url = url;
    this.protocols = protocols;
    this.readyState = 0;
    this.sent = [];
    this.openedAt = Date.now();
    sockets.push(this);
    const step = plan(sockets.length - 1, this);
    setTimeout(() => step(this), 1);
  }
  send(data) {
    this.sent.push(data);
    const value = typeof data === "string" ? JSON.parse(data) : null;
    if (value?.kind === "attach" || value?.kind === "open") {
      setTimeout(() => this.onmessage?.({ data: JSON.stringify({ kind: "welcome", dictationId: "d1", role: value.role, latestSeq: 0 }) }), 1);
    }
  }
  close() {
    if (this.readyState === 3) return;
    this.readyState = 3;
    this.closedByClient = true;
  }
}

/** Opens and welcomes. */
const welcome = (socket) => {
  socket.readyState = 1;
  socket.onopen?.({});
};
/** Refused at once: `error`, then `close` (as browsers do). */
const refused = (socket) => {
  socket.readyState = 3;
  socket.onerror?.({});
  socket.onclose?.({ code: 1006 });
};
/** Node.js 22: the handshake drops, only `error` fires, and the socket stays CONNECTING. */
const errorOnly = (socket) => {
  socket.onerror?.({});
};

beforeEach(() => {
  sockets = [];
  globalThis.WebSocket = ScriptedSocket;
});
afterEach(() => {
  globalThis.WebSocket = RealWebSocket;
  delete globalThis.addEventListener;
  delete globalThis.removeEventListener;
});

const until = async (ready, ms = 5_000) => {
  for (let waited = 0; waited < ms && !ready(); waited += 5) await new Promise((resolve) => setTimeout(resolve, 5));
  return ready();
};

const open = (options = {}) =>
  connect({ url: "http://hub.invalid", hello: { kind: "attach", dictationId: "d1", role: "speaker", receivedSeq: 0 }, ...options });

test("the pause is capped at 1 s while urgent and at 5 s otherwise, jittered within half", () => {
  for (let attempt = 0; attempt < 40; attempt++) {
    const full = Math.min(100 * 2 ** attempt, 1_000);
    assert.equal(reconnectPauseMs(attempt, true, () => 0.999999), Math.round(full * (0.5 + 0.999999 / 2)));
    assert.ok(reconnectPauseMs(attempt, true, () => 0) >= full / 2);
    assert.ok(reconnectPauseMs(attempt, true, Math.random) <= 1_000);
    assert.ok(reconnectPauseMs(attempt, false, Math.random) <= 5_000);
  }
  assert.ok(reconnectPauseMs(0, true, () => 1) <= 100, "the first retry comes quickly (a hub restart)");
  assert.ok(reconnectPauseMs(3, false, () => 0) >= 400, "no hammering: the pause still grows");
});

test("a link refused again and again while urgent comes back within 1 s of the hub returning", async () => {
  let up = false;
  plan = (index) => (index === 0 || up ? welcome : refused);
  const states = [];
  const session = await open({ urgent: () => true, onState: (s) => states.push(s) });
  sockets[0].readyState = 3;
  sockets[0].onclose({ code: 1006 });
  // Long enough for the pause to grow past 1 s if it were not capped (100 · 2^6 = 6.4 s).
  await new Promise((resolve) => setTimeout(resolve, 3_500));
  const gaps = sockets.slice(1).map((s, i, all) => (i === 0 ? 0 : s.openedAt - all[i - 1].openedAt));
  assert.ok(Math.max(...gaps) <= 1_100, `gaps between attempts: ${gaps.join(" ")}`);
  const backAt = Date.now();
  up = true;
  assert.ok(await until(() => states.at(-1) === "open", 3_000), `states: ${states.join(" ")}`);
  assert.ok(Date.now() - backAt <= 1_150, `open again ${Date.now() - backAt} ms after the hub came back`);
  session.closing = true;
});

test("an online event connects again at once, without waiting out the pause", async () => {
  const listeners = new Map();
  globalThis.addEventListener = (type, fn) => listeners.set(type, fn);
  globalThis.removeEventListener = (type, fn) => listeners.get(type) === fn && listeners.delete(type);
  let up = false;
  plan = (index) => (index === 0 || up ? welcome : refused);
  const states = [];
  const session = await open({ urgent: () => false, onState: (s) => states.push(s) });
  sockets[0].readyState = 3;
  sockets[0].onclose({ code: 1006 });
  // Let the pause grow to seconds.
  await until(() => sockets.length >= 6, 4_000);
  up = true;
  const before = sockets.length;
  const at = Date.now();
  await until(() => listeners.has("online"), 2_000);
  listeners.get("online")();
  assert.ok(await until(() => states.at(-1) === "open", 500), `states: ${states.join(" ")}`);
  assert.ok(Date.now() - at < 200, "connected at once");
  assert.equal(sockets.length, before + 1);
  assert.ok(!listeners.has("online"), "the listener goes once connected");
  session.closing = true;
});

test("a socket that fires only error during the handshake counts as closed: the client tries again, once", async () => {
  plan = (index) => (index === 0 ? welcome : index === 1 ? errorOnly : welcome);
  const states = [];
  const session = await open({ onState: (s) => states.push(s) });
  // The link drops; the first attempt fires only `error` and stays CONNECTING forever.
  sockets[0].readyState = 3;
  sockets[0].onclose({ code: 1006 });
  assert.ok(await until(() => sockets.length >= 3 && states.at(-1) === "open", 5_000), `sockets ${sockets.length}, states: ${states.join(" ")}`);
  assert.ok(sockets[1].closedByClient, "the stuck socket is let go");
  await new Promise((resolve) => setTimeout(resolve, 700));
  assert.equal(sockets.length, 3, "one attempt after the error, never two");
  session.closing = true;
});

test("an error followed by a close reconnects once, not twice", async () => {
  plan = (index) => (index === 0 ? welcome : welcome);
  const states = [];
  const session = await open({ onState: (s) => states.push(s) });
  const first = sockets[0];
  first.readyState = 3;
  first.onerror({});
  first.onclose({ code: 1006 });
  assert.ok(await until(() => states.at(-1) === "open" && sockets.length === 2, 3_000), `states: ${states.join(" ")}`);
  await new Promise((resolve) => setTimeout(resolve, 600));
  assert.equal(sockets.length, 2, "one reconnect");
  assert.equal(states.filter((s) => s === "reconnecting").length, 1);
  session.closing = true;
});

// covers: REQ-NADI-009
test("a resume carries the hello's traceparent", async () => {
  const traceparent = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
  plan = () => welcome;
  const session = await open({ hello: { kind: "attach", dictationId: "d1", role: "speaker", receivedSeq: 0, traceparent } });
  sockets[0].readyState = 3;
  sockets[0].onclose({ code: 1006 });
  assert.ok(await until(() => sockets.length >= 2 && sockets[1].sent.length > 0, 3_000));
  const hellos = sockets.map((socket) => JSON.parse(socket.sent[0]));
  assert.deepEqual(hellos.map((hello) => hello.traceparent), [traceparent, traceparent]);
  session.closing = true;
});

// covers: REQ-SPEAKERS-011
test("a part's speakers reach the page and the session keeps the last of each part", async () => {
  plan = () => welcome;
  const seen = [];
  const session = await open({ onMessage: (message) => seen.push(message) });
  const speakers = (part, speaker) => ({
    part,
    speaker,
    turns: [{ fromWord: 0, toWord: 3, speaker, confidence: null }],
    people: [{ speaker, role: "interviewer", enrolled: null }],
  });
  for (const [part, speaker] of [[0, 1], [1, 2], [0, 3]]) {
    sockets[0].onmessage({ data: JSON.stringify({ kind: "speakers", speakers: speakers(part, speaker) }) });
  }
  assert.equal(seen.filter((m) => m.kind === "speakers").length, 3, "every message goes to onMessage");
  assert.deepEqual([...session.speakers.keys()].sort(), [0, 1]);
  assert.equal(session.speakers.get(0).speaker, 3, "the last of a part");
  assert.equal(session.lastSeq, 0, "not an event");
  session.closing = true;
});
