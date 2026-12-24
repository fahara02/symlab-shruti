// The client against the real server: `shruti-server --demo` on a free port, every transport,
// and a WebSocket that drops and resumes. SHRUTI_SERVER names the binary (default: the
// workspace's debug build).

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { connect } from "../index.js";

const binary = process.env.SHRUTI_SERVER
  ?? fileURLToPath(new URL("../../../target/debug/shruti-server", import.meta.url));
let server;
let url;

before(async () => {
  server = spawn(binary, ["--demo", "--listen", "127.0.0.1:0"], { stdio: ["ignore", "ignore", "pipe"] });
  url = await new Promise((resolve, reject) => {
    let log = "";
    server.stderr.on("data", (chunk) => {
      log += chunk;
      const found = log.match(/listening address=(\S+)/);
      if (found) resolve(`http://${found[1]}`);
    });
    server.on("exit", (code) => reject(new Error(`the server stopped: ${code}\n${log}`)));
  });
});

after(() => server.kill());

/** One second of a hum: the demo's scripted recogniser hears its words in any sound. */
const hum = Int16Array.from({ length: 16000 }, (_, index) => Math.round(3000 * Math.sin(index / 9)));

/** Says one part and waits for its phrase. */
async function say(session, phrases, part) {
  const answer = await session.sound({ part, partStart: part * 16000, offset: 0, pcm: hum });
  assert.equal(answer.kind, "taken");
  const cut = await session.send({ kind: "cut", part, partStart: part * 16000, length: hum.length });
  assert.equal(cut.kind, "taken");
  await session.sync();
  assert.ok(phrases.length > part, `a phrase for part ${part}`);
}

function opened(transport, phrases, seqs) {
  return connect({
    url,
    transport,
    hello: { kind: "open", profile: "inspection", role: "speaker" },
    onMessage(message) {
      if (message.kind !== "event") return;
      seqs.push(message.event.seq);
      if (message.event.kind === "phrase") phrases.push(message.event.phrase.text);
    },
  });
}

for (const transport of ["ws", "sse", "poll"]) {
  test(`a dictation over ${transport}`, async () => {
    const phrases = [], seqs = [];
    const session = await opened(transport, phrases, seqs);
    assert.ok(session.dictationId);
    await say(session, phrases, 0);
    await say(session, phrases, 1);
    assert.deepEqual(phrases, ["inspection of pump four", "valve two is closed"]);
    assert.deepEqual(seqs, [...seqs].sort((a, b) => a - b), "events in order");
    await session.close();
  });
}

test("a dropped WebSocket resumes after the last event, nothing twice", async () => {
  const phrases = [], seqs = [], states = [];
  const session = await connect({
    url,
    transport: "ws",
    hello: { kind: "open", profile: "inspection", role: "speaker" },
    onState: (state) => states.push(state),
    onMessage(message) {
      if (message.kind !== "event") return;
      seqs.push(message.event.seq);
      if (message.event.kind === "phrase") phrases.push(message.event.phrase.text);
    },
  });
  await say(session, phrases, 0);
  session.link.socket.close(4000, "dropped for the test");
  const opens = () => states.filter((state) => state === "open").length;
  for (let waited = 0; opens() < 2 && waited < 200; waited += 1) {
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.ok(states.includes("reconnecting"), states.join());
  await say(session, phrases, 1);
  assert.equal(new Set(seqs).size, seqs.length, "no event twice");
  assert.deepEqual(phrases, ["inspection of pump four", "valve two is closed"]);
  await session.close();
});

test("a refusal rejects", async () => {
  await assert.rejects(
    connect({ url, hello: { kind: "open", profile: "no-such-profile", role: "speaker" } }),
    (refusal) => refusal.kind === "refusal" && refusal.refusal.kind === "unknownProfile",
  );
});

/** Waits until `done()` holds, at most `most` ms. */
async function until(done, most = 15000) {
  for (let waited = 0; !done() && waited < most; waited += 50) {
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.ok(done(), "in time");
}

/** A speaker over `transport` that notes its states, phrases and event numbers. */
function watched(transport) {
  const watch = { phrases: [], seqs: [], states: [] };
  watch.connecting = () => connect({
    url,
    transport,
    hello: { kind: "open", profile: "inspection", role: "speaker" },
    onState: (state) => watch.states.push(state),
    onMessage(message) {
      if (message.kind !== "event") return;
      watch.seqs.push(message.event.seq);
      if (message.event.kind === "phrase") watch.phrases.push(message.event.phrase.text);
    },
  });
  return watch;
}

const UNKNOWN_SESSION = "0123456789abcdef0123456789abcdef";

// covers: REQ-SERVE-040
test("over sse, attempts grow until a welcome: no open while the server cannot be reached", async () => {
  const watch = watched("sse");
  const session = await watch.connecting();
  await say(session, watch.phrases, 0);
  const base = session.base;
  session.base = "http://127.0.0.1:1";
  const before = watch.states.length;
  session.link.abort.abort();
  session.dropped();
  await new Promise((resolve) => setTimeout(resolve, 1800));
  const meanwhile = watch.states.slice(before);
  assert.ok(!meanwhile.includes("open"), meanwhile.join());
  assert.ok(session.attempt >= 3, `attempts grow: ${session.attempt}`);
  session.base = base;
  await until(() => watch.states.slice(before).includes("open") && session.attempt === 0);
  await say(session, watch.phrases, 1);
  assert.equal(new Set(watch.seqs).size, watch.seqs.length, "no event twice");
  assert.deepEqual(watch.phrases, ["inspection of pump four", "valve two is closed"]);
  await session.close();
});

// covers: REQ-SERVE-041
test("over sse, a stream on a session the server no longer knows opens a fresh one, once", async () => {
  const watch = watched("sse");
  const session = await watch.connecting();
  await say(session, watch.phrases, 0);
  const before = watch.states.length;
  session.link.abort.abort();
  session.link.session = UNKNOWN_SESSION;
  session.dropped();
  await until(() => watch.states.slice(before).includes("open"));
  assert.notEqual(session.link.session, UNKNOWN_SESSION);
  await say(session, watch.phrases, 1);
  const connecting = watch.states.slice(before).filter((state) => state === "connecting").length;
  assert.equal(connecting, 1, watch.states.slice(before).join());
  assert.equal(new Set(watch.seqs).size, watch.seqs.length, "no event twice");
  assert.deepEqual(watch.phrases, ["inspection of pump four", "valve two is closed"]);
  await session.close();
});

// covers: REQ-SERVE-041
test("over poll, a command on a session the server no longer knows opens a fresh one", async () => {
  const watch = watched("poll");
  const session = await watch.connecting();
  await say(session, watch.phrases, 0);
  const before = watch.states.length;
  session.link.session = UNKNOWN_SESSION;
  await assert.rejects(session.send({ kind: "pause" }), /session is gone/);
  await until(() => watch.states.slice(before).includes("open"));
  assert.notEqual(session.link.session, UNKNOWN_SESSION);
  await say(session, watch.phrases, 1);
  const connecting = watch.states.slice(before).filter((state) => state === "connecting").length;
  assert.equal(connecting, 1, watch.states.slice(before).join());
  assert.equal(new Set(watch.seqs).size, watch.seqs.length, "no event twice");
  assert.deepEqual(watch.phrases, ["inspection of pump four", "valve two is closed"]);
  await session.close();
});
