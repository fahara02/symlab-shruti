import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore } from "../src/journal.js";
import { NOT_DECODED, chooseCodec, packPackets, unpackPackets } from "../src/sankshep.js";

// Sankshep through a fake capture port that answers encode requests with the fake codec: a packet
// is "SKF0" then the PCM16LE bytes of up to 320 samples, pre-skip 0.

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const tick = () => new Promise((resolve) => setTimeout(resolve, 5));
async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
}

function fakePackets(pcm) {
  const packets = [];
  for (let at = 0; at < pcm.length; at += 320) {
    const frame = pcm.subarray(at, Math.min(pcm.length, at + 320));
    const packet = new Uint8Array(4 + frame.length * 2);
    packet.set([0x53, 0x4b, 0x46, 0x30]);
    packet.set(new Uint8Array(frame.buffer, frame.byteOffset, frame.byteLength), 4);
    packets.push(packet.buffer);
  }
  return packets;
}

function fakeDecode(command) {
  const parts = command.packets.map((b64) => Buffer.from(b64, "base64").subarray(4));
  const bytes = Buffer.concat(parts);
  const pcm = new Int16Array(bytes.buffer, bytes.byteOffset, bytes.length / 2);
  return pcm.slice(command.preSkip, command.preSkip + command.samples);
}

/** A hub whose welcome may say `sankshep: true`; it may refuse every Sankshep sound. */
function fakeHub({ flag = true, refuse = false } = {}) {
  const hub = { dictations: new Map(), sessions: [], next: 1, flag, refuse };
  hub.connect = async (options) => {
    const id = options.hello.kind === "open" ? `d${hub.next++}` : options.hello.dictationId;
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: [], commands: [], coded: [] });
    const record = hub.dictations.get(id);
    const session = {
      dictationId: id,
      lastSeq: 0,
      up: true,
      async send(command) {
        if (!session.up) throw new Error("disconnected");
        if (command.kind === "sound" && command.codec === "opus") {
          if (hub.refuse) return { kind: "refused", why: { kind: "conflict", rule: NOT_DECODED } };
          record.coded.push(command);
          record.sound.push({ part: command.part, partStart: command.partStart, offset: 0, length: command.samples, pcm: fakeDecode(command), coded: true });
          return { kind: "taken" };
        }
        record.commands.push(command);
        return { kind: "taken" };
      },
      async sound(frame) {
        if (!session.up) throw new Error("disconnected");
        record.sound.push({ part: frame.part, partStart: frame.partStart, offset: frame.offset, length: frame.pcm.length, pcm: frame.pcm.slice() });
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
        options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: 0, ...(hub.flag ? { sankshep: true } : {}) });
      },
    };
    hub.sessions.push(session);
    options.onState("open");
    options.onMessage({ kind: "welcome", dictationId: id, role: options.hello.role, latestSeq: 0, ...(hub.flag ? { sankshep: true } : {}) });
    return session;
  };
  return hub;
}

/** A capture port: frames go in with `onEvent`; encode requests are answered as `mode` says. */
function fakePort(mode = "opus") {
  const port = { mode, requests: [] };
  port.postMessage = (message) => {
    if (message?.type !== "encode") return;
    port.requests.push(message);
    if (message.codec !== "opus" || port.mode === "silent") return;
    const pcm = new Int16Array(message.pcm);
    const event = port.mode === "opus"
      ? { type: "encoded", id: message.id, atSample: message.atSample, codec: "opus", samples: pcm.length, preSkip: 0, packets: fakePackets(pcm) }
      : { type: "encoded", id: message.id, atSample: message.atSample, codec: "pcm", samples: pcm.length, preSkip: 0, packets: [], why: "unsupported" };
    setTimeout(() => port.onEvent(event), 1);
  };
  return port;
}

async function setup({ sankshep = { force: "opus", encodeTimeoutMs: 100 }, hub = fakeHub(), mode = "opus", mark = true } = {}) {
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const journal = new Journal(new MemoryStore(), { owner: "ann", key: async () => key }, { chunkSamples: 1_600 });
  const coordinator = new Coordinator({
    connect: hub.connect, url: "http://hub", transport: "ws", cutting: POLICY, detector: {}, journal,
    micLock: async () => () => {},
    tabGone: () => new Promise(() => {}),
    consume: (port, onEvent) => {
      port.onEvent = onEvent;
      return () => {
        port.closed = true;
      };
    },
    now: () => Date.now(),
    sankshep,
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
  await call({ t: "attach", dictationId: "v1", role: "speaker" });
  const port = fakePort(mode);
  await call({ t: "speak", dictationId: "v1", port });
  if (mark) port.onEvent({ type: "sankshep", atSample: 0, codec: "opus", why: "available" });
  const record = () => hub.dictations.get("v1");
  return { hub, call, port, record, journal, coordinator };
}

/** Loud frames of 20 ms; the samples sent, kept for comparing. */
function speakFor(port, ms, into = []) {
  for (let i = 0; i < ms / 20; i++) {
    const pcm = new Int16Array(320);
    for (let k = 0; k < 320; k++) pcm[k] = ((k * 7919 + i * 31) % 12001) - 6000;
    into.push(...pcm);
    port.onEvent({ type: "frame", pcm: pcm.buffer, samples: 320, segment: 0 });
  }
  return into;
}

function cuts(record) {
  return record.commands.filter((c) => c.kind === "cut").sort((a, b) => a.part - b.part);
}

/** The samples the hub heard for one part, by offset. */
function heard(record, part) {
  const pieces = record.sound.filter((s) => s.part === part).sort((a, b) => a.offset - b.offset);
  return pieces.flatMap((s) => [...s.pcm]);
}

// The policy cuts a loud stretch at hardMaxMs (8 s): 9 s of speech gives part 0 cut live (it may
// go as Sankshep) and part 1 cut at the stop (the last part at a stop always goes as PCM: Ison's
// worker answers nothing after its end).

// covers: REQ-SANKSHEP-030
test("with sankshep off, or a welcome without the flag, or no ready mark from Ison, no part goes as Sankshep", async () => {
  for (const options of [{ sankshep: false }, { hub: fakeHub({ flag: false }) }, { mark: false }]) {
    const { call, port, record } = await setup(options);
    speakFor(port, 9_000);
    await call({ t: "stopSpeaking", dictationId: "v1" });
    await until(() => cuts(record()).length === 2);
    assert.equal(record().coded.length, 0, "never a Sankshep sound");
    assert.equal(port.requests.filter((r) => r.codec === "opus").length, 0, "Ison is never asked to encode");
    for (const cut of cuts(record())) assert.equal(heard(record(), cut.part).length, cut.length, "each part went as PCM, whole");
  }
});

// covers: REQ-SANKSHEP-031, REQ-SANKSHEP-032
test("a Sankshep part is kept with its packets, sent whole before its cut, and never also as PCM", async () => {
  const { call, port, record, journal } = await setup();
  const said = speakFor(port, 4_000);
  await tick();
  assert.equal(record().sound.length, 0, "a Sankshep part's sound is not sent live");
  assert.ok((await journal.from("v1", 0, 0)).some((r) => r.kind === "sound"), "its PCM is kept as it comes");
  speakFor(port, 5_000, said);
  await until(() => record().coded.length === 1 && cuts(record()).length === 1);
  const cut = cuts(record())[0];
  assert.equal(cut.part, 0);
  assert.equal(record().sound.filter((s) => s.part === 0).length, 1, "one Sankshep sound, no PCM for that part");
  assert.deepEqual(heard(record(), 0), said.slice(0, cut.length), "the packets decode to the part's samples");
  const kept = await journal.from("v1", 0, 0);
  const row = kept.find((r) => r.kind === "sankshep" && r.part === 0);
  assert.ok(row, "the journal keeps the packets in a sankshep row");
  assert.equal(row.samples, cut.length);
  assert.ok(kept.some((r) => r.kind === "sound" && r.part === 0), "beside the PCM rows");
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => cuts(record()).length === 2);
  const last = cuts(record())[1];
  assert.deepEqual(heard(record(), 1), said.slice(cut.length, cut.length + last.length), "the part at the stop goes as PCM");
  assert.equal(record().coded.length, 1);
});

// covers: REQ-SANKSHEP-033
test("after a reconnect a kept Sankshep part goes again exactly as it was kept, and its PCM stays home", async () => {
  const { hub, call, port, record } = await setup();
  speakFor(port, 9_000);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => record().coded.length === 1 && cuts(record()).length === 2);
  const first = record().coded[0];
  const pcmOf0 = () => record().sound.filter((s) => s.part === 0 && !s.coded).length;
  assert.equal(pcmOf0(), 0);
  hub.sessions.at(-1).drop();
  await tick();
  hub.sessions.at(-1).back();
  await until(() => record().coded.length === 2);
  assert.deepEqual(record().coded[1], first, "the same packets, unchanged");
  await tick();
  assert.equal(pcmOf0(), 0, "no PCM row of that part was sent");
  assert.ok(record().sound.some((s) => s.part === 1 && !s.coded), "the PCM part goes again as PCM");
});

// covers: REQ-SANKSHEP-034
test("when Ison cannot encode (pcm answer, or none in time) the part goes as PCM, once", async () => {
  for (const mode of ["pcm", "silent"]) {
    const { call, port, record, coordinator } = await setup({ mode });
    const said = speakFor(port, 9_000);
    await until(() => cuts(record()).length === 1, 3_000);
    const cut = cuts(record())[0];
    assert.equal(record().coded.length, 0, `${mode}: no Sankshep sound`);
    assert.deepEqual(heard(record(), 0), said.slice(0, cut.length), `${mode}: the part's PCM, whole and once`);
    assert.equal(coordinator.stats.sankshepFellBack, 1);
    await call({ t: "stopSpeaking", dictationId: "v1" });
  }
});

// covers: REQ-SANKSHEP-035
test("a hub that answers 'sankshep not decoded' gets that part again as PCM, and later parts as PCM", async () => {
  const hub = fakeHub({ refuse: true });
  const { call, port, record } = await setup({ hub });
  const said = speakFor(port, 9_000);
  await until(() => heard(record(), 0).length > 0 && cuts(record()).length === 1);
  const cut = cuts(record())[0];
  assert.deepEqual(heard(record(), 0), said.slice(0, cut.length), "the refused part arrives as PCM");
  await call({ t: "stopSpeaking", dictationId: "v1" });
  const port2 = fakePort();
  await call({ t: "speak", dictationId: "v1", port: port2 });
  port2.onEvent({ type: "sankshep", atSample: 0, codec: "opus", why: "available" });
  speakFor(port2, 9_000);
  await call({ t: "stopSpeaking", dictationId: "v1" });
  await until(() => cuts(record()).length === 4);
  assert.equal(port2.requests.filter((r) => r.codec === "opus").length, 0, "no more encoding for this dictation");
});

// covers: REQ-SANKSHEP-036
test("a re-home moves a sankshep row with its packets, renumbered and sealed again", async () => {
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const journal = new Journal(new MemoryStore(), { owner: "ann", key: async () => key }, { chunkSamples: 1_600 });
  const pcm = new Int16Array(960).map((_, i) => (i * 37) % 2000);
  await journal.sound("old", 3, 48_000, 0, pcm);
  await journal.cut("old", 3, 48_000, pcm.length, true, {});
  await journal.sankshep("old", 3, 48_000, { samples: pcm.length, preSkip: 0, packets: fakePackets(pcm) });
  const moved = await journal.rehome("old", "new");
  assert.deepEqual([moved.partShift, moved.startShift], [3, 48_000]);
  const rows = await journal.from("new", 0, 0);
  const row = rows.find((r) => r.kind === "sankshep");
  assert.deepEqual([row.part, row.partStart, row.samples], [0, 0, pcm.length]);
  assert.deepEqual(row.packets.map((p) => [...p]), fakePackets(pcm).map((p) => [...new Uint8Array(p)]), "the same packets");
  assert.equal((await journal.from("old", 0, 0)).length, 0, "nothing left under the old dictation");
});

// covers: REQ-SANKSHEP-037
test("the policy chooses Sankshep on a weak link or a long backlog, and packets pack and unpack exactly", () => {
  assert.equal(chooseCodec({ linkWeak: false, backlogMs: 0 }), "pcm");
  assert.equal(chooseCodec({ linkWeak: true, backlogMs: 0 }), "opus");
  assert.equal(chooseCodec({ linkWeak: false, backlogMs: 10_000 }), "opus");
  assert.equal(chooseCodec({ linkWeak: false, backlogMs: 3_000 }, { backlogMs: 2_000 }), "opus");
  const packets = [new Uint8Array([1, 2, 3]), new Uint8Array(0), new Uint8Array(300).fill(7)];
  assert.deepEqual(unpackPackets(packPackets(packets)).map((p) => [...p]), packets.map((p) => [...p]));
});
