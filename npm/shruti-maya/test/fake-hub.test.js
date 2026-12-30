import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { FakeHub } from "../src/fake-hub.js";
import { script } from "../src/recogniser.js";
import { seeded } from "../src/prng.js";
import { connect } from "../../shruti-client/index.js";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** The repository's client against the fake hub, through its fake WebSocket. */
async function client(hub, hello, sink = []) {
  const saved = globalThis.WebSocket;
  globalThis.WebSocket = hub.WebSocket;
  try {
    return await connect({ url: hub.url, transport: "ws", hello, onMessage: (m) => sink.push(m), onState: (s) => sink.push({ kind: "state", s }) });
  } finally {
    globalThis.WebSocket = saved;
  }
}

function voice(n, seed) {
  const pcm = new Int16Array(n);
  for (let i = 0; i < n; i++) pcm[i] = Math.round(3000 * Math.sin((i * (seed + 3)) / 7));
  return pcm;
}

// covers: REQ-MAYA-006
test("the fake hub speaks the protocol: welcome, one speaker, takeover, phrases with their sound's digest, in order", async () => {
  const rand = seeded(5);
  const hub = new FakeHub(rand, script(rand, { latency: [1, 30] }), { expiryMs: 300 });
  const got = [];
  const speaker = await client(hub, { kind: "open", profile: "p", role: "speaker" }, got);
  const id = speaker.dictationId;
  assert.match(id, /^fd/);
  // A second speaker is refused; with takeOver it replaces the first.
  await assert.rejects(client(hub, { kind: "attach", dictationId: id, role: "speaker", receivedSeq: 0 }), (e) => e.refusal?.kind === "speakerPresent");
  // Parts heard out of order still commit in order; each phrase carries soundSha256.
  const a = voice(8_000, 1);
  const b = voice(6_000, 2);
  await speaker.sound({ part: 1, partStart: 8_000, offset: 0, pcm: b });
  await speaker.send({ kind: "cut", part: 1, partStart: 8_000, length: 6_000, saidAtMs: 2 });
  await speaker.sound({ part: 0, partStart: 0, offset: 0, pcm: a });
  assert.deepEqual(await speaker.send({ kind: "cut", part: 0, partStart: 0, length: 8_000, saidAtMs: 1 }), { kind: "taken" });
  assert.deepEqual(await speaker.send({ kind: "cut", part: 0, partStart: 0, length: 8_000 }), { kind: "alreadyHad" });
  // Sound after a hole is refused with where the hub expects it.
  assert.deepEqual(await speaker.sound({ part: 2, partStart: 14_000, offset: 320, pcm: voice(320, 3) }), { kind: "refused", why: { kind: "gap", expected: 0 } });
  for (let i = 0; i < 100 && got.filter((m) => m.event?.kind === "phrase").length < 2; i++) await wait(10);
  const phrases = got.filter((m) => m.kind === "event" && m.event.kind === "phrase").map((m) => m.event.phrase);
  assert.deepEqual(phrases.map((p) => p.part), [0, 1]);
  const sha = (pcm) => createHash("sha256").update(new Uint8Array(pcm.buffer)).digest("hex");
  assert.equal(phrases[0].soundSha256, sha(a));
  assert.equal(phrases[1].soundSha256, sha(b));
  assert.equal(phrases[0].saidAtMs, 1);
  const other = [];
  const second = await client(hub, { kind: "attach", dictationId: id, role: "speaker", receivedSeq: 0, takeOver: true }, other);
  for (let i = 0; i < 50 && !got.some((m) => m.kind === "closed"); i++) await wait(10);
  assert.ok(got.some((m) => m.kind === "closed" && m.reason === "replaced"), "the first speaker is replaced");
  // A viewer may not send sound: notAllowed.
  const viewer = await client(hub, { kind: "attach", dictationId: id, role: "viewer", receivedSeq: 0 });
  const answer = await viewer.send({ kind: "cut", part: 5, partStart: 0, length: 1 });
  assert.equal(answer.kind, "notAllowed");
  // A part that never came, with later parts in: missing after a wait.
  await second.sound({ part: 3, partStart: 20_000, offset: 0, pcm: voice(4_000, 4) });
  await second.send({ kind: "cut", part: 3, partStart: 20_000, length: 4_000 });
  for (let i = 0; i < 100 && !other.some((m) => m.event?.kind === "missing"); i++) await wait(10);
  assert.ok(other.some((m) => m.event?.kind === "missing" && m.event.missing.part === 2), "part 2 reported missing");
  // With no session for the expiry, the dictation is gone.
  await second.close();
  await viewer.close();
  await wait(450);
  await assert.rejects(client(hub, { kind: "attach", dictationId: id, role: "viewer", receivedSeq: 0 }), (e) => e.refusal?.kind === "gone");
  await speaker.close().catch(() => {});
});

// covers: REQ-MAYA-006
test("a fake hub killed and started again keeps its journal, loses its sound and asks the speaker to send again", async () => {
  const rand = seeded(6);
  const hub = new FakeHub(rand, script(rand, { latency: [1, 5] }), { expiryMs: 10_000 });
  const got = [];
  const s = await client(hub, { kind: "open", profile: "p", role: "speaker" }, got);
  const id = s.dictationId;
  await s.sound({ part: 0, partStart: 0, offset: 0, pcm: voice(4_000, 1) });
  await s.send({ kind: "cut", part: 0, partStart: 0, length: 4_000 });
  for (let i = 0; i < 50 && !got.some((m) => m.event?.kind === "phrase"); i++) await wait(10);
  await s.sound({ part: 1, partStart: 4_000, offset: 0, pcm: voice(2_000, 2) });
  hub.kill();
  await s.close().catch(() => {});
  hub.restart();
  const again = [];
  await client(hub, { kind: "attach", dictationId: id, role: "speaker", receivedSeq: 1 }, again);
  for (let i = 0; i < 50 && !again.some((m) => m.kind === "note"); i++) await wait(10);
  assert.deepEqual(again.find((m) => m.kind === "note")?.note, { kind: "sendAgainFrom", part: 1, offset: 0 });
});

// covers: REQ-MAYA-006
test("a speaker that takes over is told where to go on; the part its predecessor left without a cut is cut at what arrived", async () => {
  const rand = seeded(7);
  const hub = new FakeHub(rand, script(rand, { latency: [1, 5] }), { expiryMs: 10_000 });
  const got = [];
  const first = await client(hub, { kind: "open", profile: "p", role: "speaker" }, got);
  const id = first.dictationId;
  assert.equal(got.find((m) => m.kind === "welcome")?.nextPart, 0);
  await first.sound({ part: 0, partStart: 0, offset: 0, pcm: voice(3_000, 1) });
  const other = [];
  const second = await client(hub, { kind: "attach", dictationId: id, role: "speaker", receivedSeq: 0, takeOver: true }, other);
  const welcome = other.find((m) => m.kind === "welcome");
  assert.deepEqual([welcome.nextPart, welcome.nextPartStart], [1, 3_000], "after the part the first speaker began");
  await second.sound({ part: 1, partStart: 3_000, offset: 0, pcm: voice(2_000, 2) });
  await second.send({ kind: "cut", part: 1, partStart: 3_000, length: 2_000 });
  for (let i = 0; i < 150 && other.filter((m) => m.event?.kind === "phrase").length < 2; i++) await wait(10);
  const phrases = other.filter((m) => m.event?.kind === "phrase").map((m) => [m.event.phrase.part, m.event.phrase.length]);
  assert.deepEqual(phrases, [[0, 3_000], [1, 2_000]]);
  assert.ok(other.some((m) => m.kind === "note" && m.note.kind === "cutByEngine" && m.note.part === 0), "the hub says it cut part 0");
  const viewer = [];
  await client(hub, { kind: "attach", dictationId: id, role: "viewer", receivedSeq: 0 }, viewer);
  assert.equal(viewer.find((m) => m.kind === "welcome").nextPart, undefined, "only a speaker is told");
  await second.close();
  await first.close().catch(() => {});
});
