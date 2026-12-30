// Sanchay, the device journal: per-recording keys under a per-person wrapping key, rotation,
// sign-out, lost keys, eviction, migration from the first row format, and the quota.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.js";
import { Journal, MemoryStore, ROW_FORMAT } from "../src/journal.js";
import { Quota } from "../src/quota.js";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const pcm = (n, value) => new Int16Array(n).fill(value);
const hex = (buffer) => Buffer.from(buffer).toString("hex");
/** Waits until `ready()` holds, at most `ms`; a run that does not settle fails at its assertion. */
async function until(ready, ms = 3_000) {
  for (let waited = 0; waited < ms && !(await ready()); waited += 10) await new Promise((resolve) => setTimeout(resolve, 10));
}

function journal(store, owner, extra = {}) {
  const events = { dropped: [], keyLost: [], evicted: [] };
  const j = new Journal(
    store,
    { owner, key: extra.legacyKey ? async () => extra.legacyKey : undefined, bytesMax: extra.bytesMax ?? 50_000_000, ageMaxMs: 3_600_000 },
    {
      onDropped: (d) => events.dropped.push(d),
      onKeyLost: (r) => events.keyLost.push(r),
      onEvicted: (r) => events.evicted.push(r),
      marker: extra.marker ?? null,
      now: extra.now ?? (() => 1_000),
      chunkSamples: extra.chunkSamples ?? 1_600,
    },
  );
  return { j, events };
}

/** Says a whole part: its sound in chunks, then its cut. */
async function say(j, dictationId, part, value, samples = 3_200) {
  for (let at = 0; at < samples; at += 1_600) await j.sound(dictationId, part, part * samples, at, pcm(1_600, value));
  await j.cut(dictationId, part, part * samples, samples, true);
}

const soundRows = async (store, dictationId) => (await store.list()).filter((r) => r.kind === "sound" && (dictationId === undefined || r.dictationId === dictationId));

// covers: REQ-SANCHAY-001
test("each recording has its own key, and every row its own nonce: none repeats over 10 000 rows", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", { chunkSamples: 16 });
  const ROWS = 10_000;
  for (let i = 0; i < ROWS; i++) await j.sound("rec-1", 0, 0, i * 16, pcm(16, i % 1000));
  await j.flushAll("rec-1");
  await j.sound("rec-2", 0, 0, 0, pcm(16, 5));
  await j.flushAll("rec-2");
  const rows = await soundRows(store);
  assert.equal(rows.length, ROWS + 1);
  assert.ok(rows.every((r) => r.v === ROW_FORMAT));
  const nonces = new Set(rows.map((r) => hex(r.iv)));
  assert.equal(nonces.size, rows.length, "no nonce is used twice");
  const keyOf = (id) => new Set(rows.filter((r) => r.dictationId === id).map((r) => r.keyId));
  assert.equal(keyOf("rec-1").size, 1, "one key for the whole recording");
  assert.notDeepEqual([...keyOf("rec-1")], [...keyOf("rec-2")], "another recording, another key");
  // The recording keys are kept wrapped only: no raw key in the store.
  for (const record of await store.table("keys").list()) {
    assert.ok(record.wrapped instanceof ArrayBuffer && record.wrapped.byteLength === 48);
    assert.equal("raw" in record, false);
  }
  // A row moved under the other recording's key does not open.
  const row = rows.find((r) => r.dictationId === "rec-1");
  await assert.rejects(j.unseal({ ...row, keyId: [...keyOf("rec-2")][0] }));
  assert.equal((await j.from("rec-1", 0, 0)).length, ROWS);
});

// covers: REQ-SANCHAY-002
test("two people on one device: each has a non-extractable wrapping key, and neither can read the other's rows", async () => {
  const store = new MemoryStore();
  const ann = journal(store, "ann");
  const bob = journal(store, "bob");
  await say(ann.j, "rec-a", 0, 1);
  await say(bob.j, "rec-b", 0, 2);
  const wraps = await store.table("wraps").list();
  assert.deepEqual(wraps.map((w) => w.owner).sort(), ["ann", "bob"], "one wrapping key per person, bound to them");
  for (const wrap of wraps) {
    assert.equal(wrap.cryptoKey.extractable, false);
    assert.deepEqual([...wrap.cryptoKey.usages].sort(), ["unwrapKey", "wrapKey"]);
    await assert.rejects(crypto.subtle.exportKey("raw", wrap.cryptoKey), "a wrapping key can never be read out");
  }
  assert.deepEqual(await bob.j.from("rec-a", 0, 0), []);
  assert.deepEqual(await bob.j.kept(), [{ dictationId: "rec-b", parts: 1, bytes: (await bob.j.kept())[0].bytes, oldestAtMs: 1_000 }]);
  const annRow = (await soundRows(store, "rec-a"))[0];
  await assert.rejects(bob.j.unseal(annRow), { code: "wrongOwner" });
  await assert.rejects(bob.j.unseal({ ...annRow, owner: "bob" }), { code: "keyLost" }, "Ann's recording key is not Bob's to unwrap");
  // Bob opening the journal reports nothing of Ann's rows as lost.
  await bob.j.openJournal();
  assert.deepEqual(bob.events.keyLost, []);
  assert.equal((await ann.j.from("rec-a", 0, 0)).filter((r) => r.kind === "sound")[0].pcm[0], 1);
});

// covers: REQ-SANCHAY-003
test("a rotated key: new recordings use the new wrapping key, old rows stay readable unchanged, then go once sent", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann");
  await say(j, "old", 0, 1);
  await say(j, "old", 1, 2);
  const before = (await soundRows(store, "old")).map((r) => [r.key, hex(r.sealed), hex(r.iv)]);
  await j.rotateKey();
  await say(j, "new", 0, 3);
  const after = (await soundRows(store, "old")).map((r) => [r.key, hex(r.sealed), hex(r.iv)]);
  assert.deepEqual(after, before, "nothing is sealed again");
  const keys = await store.table("keys").list();
  const wrapOf = (id) => keys.find((k) => k.dictationId === id).wrapId;
  assert.notEqual(wrapOf("old"), wrapOf("new"));
  const wraps = await store.table("wraps").list();
  assert.equal(wraps.length, 2);
  assert.ok(wraps.find((w) => w.key === wrapOf("old")).retiredAtMs, "the old wrapping key is retired");
  assert.deepEqual((await j.from("old", 0, 0)).map((r) => r.kind), ["sound", "sound", "cut", "sound", "sound", "cut"]);
  // A reload reads the old rows too.
  assert.equal((await journal(store, "ann").j.from("old", 0, 0))[0].pcm[0], 1);
  await j.finished("old", [0, 1]);
  assert.deepEqual(await soundRows(store, "old"), []);
  assert.deepEqual((await store.table("keys").list()).map((k) => k.dictationId), ["new"], "the sent recording's key goes");
  assert.deepEqual((await store.table("wraps").list()).map((w) => w.key), [wrapOf("new")], "the retired wrapping key goes with its last recording");
  assert.equal((await j.from("new", 0, 0))[0].pcm[0], 3);
});

// covers: REQ-SANCHAY-004
test("sign-out keeps the wrapping key while anything is unsent, lets it go once all is sent, or discards on request", async () => {
  const store = new MemoryStore();
  const ann = journal(store, "ann");
  const bob = journal(store, "bob");
  await say(bob.j, "rec-b", 0, 9);
  await say(ann.j, "rec-a", 0, 1);
  await ann.j.sound("rec-a", 1, 3_200, 0, pcm(400, 2)); // waiting in memory, not written yet
  await assert.rejects(ann.j.signOut(), (error) => {
    assert.equal(error.code, "unsentKept");
    assert.deepEqual({ ...error.detail, bytes: error.detail.bytes > 0 }, { dictations: 1, parts: 2, bytes: true });
    return true;
  });
  assert.ok((await store.table("wraps").list()).some((w) => w.owner === "ann"), "refused: the key stays");
  await ann.j.cut("rec-a", 1, 3_200, 400, true);
  await ann.j.finished("rec-a", [0, 1]);
  assert.deepEqual(await ann.j.signOut(), { dropped: [] });
  assert.deepEqual((await store.table("wraps").list()).map((w) => w.owner), ["bob"], "only Ann's key goes");
  assert.deepEqual((await store.table("keys").list()).map((k) => k.owner), ["bob"]);
  // Discard: Bob's rows go now, reported, and then his keys.
  const { dropped } = await bob.j.signOut({ discard: true });
  assert.deepEqual(dropped.map((d) => [d.dictationId, d.reason, d.parts]), [["rec-b", "discarded", 1]]);
  assert.deepEqual(bob.events.dropped.map((d) => d.reason), ["discarded"]);
  assert.deepEqual(await store.list(), []);
  assert.deepEqual(await store.table("wraps").list(), []);
  assert.deepEqual(await store.table("keys").list(), []);
});

// covers: REQ-SANCHAY-005
test("a lost wrapping key: the recording is reported once with its parts and bytes, then its unreadable rows go", async () => {
  const store = new MemoryStore();
  await say(journal(store, "ann").j, "rec", 0, 1);
  await say(journal(store, "ann").j, "rec", 1, 2);
  await say(journal(store, "ann").j, "other", 0, 3);
  const bytes = (await store.list()).filter((r) => r.dictationId === "rec").reduce((sum, r) => sum + r.bytes, 0);
  // Site data partly cleared: the wrapping keys are gone, the rows are not.
  store.table("wraps").map.clear();
  const { j, events } = journal(store, "ann");
  const opened = await j.openJournal();
  assert.deepEqual(events.keyLost.map((r) => [r.dictationId, r.parts, r.bytes]).sort(), [["other", 1, (await j.lostReports("other"))[0].bytes], ["rec", 2, bytes]]);
  assert.deepEqual(opened.keyLost.length, 2);
  assert.deepEqual(await soundRows(store), [], "the unreadable rows go once reported");
  assert.deepEqual(await j.from("rec", 0, 0), [], "nothing of a lost part is sent, not even its cut");
  assert.deepEqual((await j.lostReports("rec")).map((r) => [r.part, r.last, r.why, r.bytes]), [[0, 1, "keyLost", bytes]]);
  assert.deepEqual(await j.kept(), [], "a report is not kept sound");
  await j.openJournal();
  await journal(store, "ann").j.openJournal();
  assert.equal(events.keyLost.length, 2, "told once");
  // A recording key that does not unwrap (a broken record) is lost the same way, found on a resend.
  await say(j, "third", 0, 4);
  const record = (await store.table("keys").list()).find((k) => k.dictationId === "third");
  await store.table("keys").put({ ...record, wrapped: new ArrayBuffer(48) });
  const fresh = journal(store, "ann");
  assert.deepEqual(await fresh.j.from("third", 0, 0), []);
  assert.deepEqual(fresh.events.keyLost.map((r) => [r.dictationId, r.parts]), [["third", 1]]);
  assert.deepEqual(await fresh.j.from("third", 0, 0), []);
  assert.equal(fresh.events.keyLost.length, 1);
});

/** A small fake hub: what reached it, by dictation. */
function fakeHub() {
  const hub = { dictations: new Map() };
  hub.record = (id) => {
    if (!hub.dictations.has(id)) hub.dictations.set(id, { sound: [], commands: [] });
    return hub.dictations.get(id);
  };
  hub.connect = async (options) => {
    const id = options.hello.dictationId;
    const record = hub.record(id);
    const session = {
      dictationId: id,
      lastSeq: 0,
      async send(command) {
        record.commands.push(command);
        return { kind: "taken" };
      },
      async sound({ part, offset, pcm: samples }) {
        record.sound.push({ part, offset, length: samples.length });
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

function coordinatorWith(journalOf, quota = null, consume = null) {
  const hub = fakeHub();
  const inbox = [];
  const coordinator = new Coordinator({
    connect: hub.connect,
    url: "http://hub",
    transport: "ws",
    cutting: POLICY,
    detector: {},
    journal: journalOf,
    quota,
    micLock: async () => () => {},
    tabGone: () => new Promise(() => {}),
    consume:
      consume ??
      ((port, onEvent) => {
        port.onEvent = onEvent;
        return () => {};
      }),
    now: () => Date.now(),
  });
  coordinator.addTab("a", (message) => inbox.push(message));
  const call = async (message) => {
    const req = Math.random();
    await coordinator.fromTab("a", { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code, detail: reply.error.detail });
    return reply.value;
  };
  const journalEvents = () => inbox.filter((m) => m.t === "journal").map((m) => m.event);
  const stateOf = (id) => inbox.findLast((m) => m.t === "state" && m.dictationId === id)?.state;
  return { hub, coordinator, inbox, call, journalEvents, stateOf };
}

// covers: REQ-SANCHAY-005
test("a lost key is told to the app once and to the hub, which takes a lostOnDevice report per run of parts", async () => {
  const store = new MemoryStore();
  const writer = journal(store, "ann").j;
  await say(writer, "v1", 0, 1);
  await say(writer, "v1", 1, 2);
  await say(writer, "v1", 3, 3);
  store.table("wraps").map.clear();
  const { j } = journal(store, "ann");
  const t = coordinatorWith(j);
  await j.openJournal();
  assert.deepEqual(t.journalEvents().map((e) => [e.kind, e.dictationId, e.parts]), [["keyLost", "v1", 3]]);
  await t.call({ t: "attach", dictationId: "v1", role: "speaker" });
  await until(async () => (await j.lostReports("v1")).length === 0);
  const sent = t.hub.record("v1").commands.filter((c) => c.kind === "lostOnDevice");
  assert.deepEqual(sent.map((c) => [c.part, c.last, c.why, c.bytes > 0]), [[0, 1, "keyLost", true], [3, 3, "keyLost", true]]);
  assert.deepEqual(await j.lostReports("v1"), [], "the report goes once the hub took it");
  assert.equal(t.hub.record("v1").commands.filter((c) => c.kind === "cut").length, 0, "no cut of a lost part");
  await j.openJournal();
  assert.equal(t.journalEvents().length, 1, "told once");
  // A journal event told before any tab joined reaches the first tab.
  const later = coordinatorWith(null);
  later.coordinator.tabs.clear();
  later.coordinator.journalEvent({ kind: "keyLost", dictationId: "x", parts: 1, bytes: 1 });
  const inbox = [];
  later.coordinator.addTab("b", (m) => inbox.push(m));
  assert.deepEqual(inbox.filter((m) => m.t === "journal").map((m) => m.event.dictationId), ["x"]);
});

/** Seals a row as the first format did: under the host key, without a recording key. */
async function firstFormatRow(key, owner, dictationId, part, offset, samples) {
  const pad = (n) => String(n).padStart(12, "0");
  const row = { owner, dictationId, part, partStart: 0, offset, kind: "sound", atMs: 500 };
  row.key = `${owner}\u0000${dictationId}\u0000${pad(part)}\u0000${pad(offset)}\u0000sound`;
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const additionalData = new TextEncoder().encode(`${owner}\u0000${dictationId}\u0000${part}\u0000${offset}\u0000sound`);
  const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData }, key, new Uint8Array(samples.buffer));
  return { ...row, iv: iv.buffer, sealed, bytes: sealed.byteLength + 12 };
}

// covers: REQ-SANCHAY-006
test("rows of the first format are read with the host key, sent and deleted, never sealed again; without the key they are reported", async () => {
  const hostKey = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const store = new MemoryStore();
  await store.put(await firstFormatRow(hostKey, "ann", "rec", 0, 0, pcm(800, 7)));
  await store.put(await firstFormatRow(hostKey, "ann", "rec", 0, 800, pcm(800, 8)));
  await store.put({ key: "ann\u0000rec\u0000000000000000\u0000000000001600\u0000cut", owner: "ann", dictationId: "rec", part: 0, partStart: 0, offset: 1_600, kind: "cut", voiced: true, atMs: 500, bytes: 64 });
  const old = structuredClone(await soundRows(store));
  const { j, events } = journal(store, "ann", { legacyKey: hostKey });
  await j.openJournal();
  assert.deepEqual(events.keyLost, []);
  // The recording goes on in the new format beside its old rows.
  await j.sound("rec", 1, 1_600, 0, pcm(1_600, 9));
  await j.cut("rec", 1, 1_600, 1_600, true);
  const again = await j.from("rec", 0, 0);
  assert.deepEqual(again.map((r) => [r.kind, r.part, r.kind === "sound" ? r.pcm[0] : r.length]), [["sound", 0, 7], ["sound", 0, 8], ["cut", 0, 1_600], ["sound", 1, 9], ["cut", 1, 1_600]]);
  assert.deepEqual((await soundRows(store)).filter((r) => r.v === undefined).map((r) => hex(r.sealed)), old.map((r) => hex(r.sealed)), "old rows are never sealed again");
  await j.finished("rec", [0, 1]);
  assert.deepEqual(await store.list(), []);
  // Without the host key, rows of the first format are reported, never silently lost.
  const second = new MemoryStore();
  await second.put(await firstFormatRow(hostKey, "ann", "rec", 0, 0, pcm(800, 7)));
  await second.put(await firstFormatRow(hostKey, "ann", "rec", 2, 0, pcm(800, 7)));
  const keyless = journal(second, "ann");
  await keyless.j.openJournal();
  assert.deepEqual(keyless.events.keyLost.map((r) => [r.dictationId, r.parts, r.why]), [["rec", 2, "keyLost"]]);
  assert.deepEqual((await keyless.j.lostReports("rec")).map((r) => [r.part, r.last]), [[0, 0], [2, 2]]);
});

// covers: REQ-SANCHAY-008
test("rows the browser evicted are told once against the marker; rows sent and deleted never look evicted", async () => {
  const marker = new MemoryStore();
  const store = new MemoryStore();
  const first = journal(store, "ann", { marker });
  assert.deepEqual(await first.j.openJournal(), { evicted: null, keyLost: [] });
  await say(first.j, "kept-1", 0, 1);
  await say(first.j, "kept-2", 0, 2);
  await say(first.j, "sent", 0, 3);
  await first.j.finished("sent", [0]);
  // The browser took one recording's rows.
  for (const row of await store.list()) if (row.dictationId === "kept-1") store.rows.delete(row.key);
  const second = journal(store, "ann", { marker });
  const { evicted } = await second.j.openJournal();
  assert.deepEqual({ ...evicted, dictations: evicted.dictations.map((d) => d.dictationId) }, { whole: false, dictations: ["kept-1"] });
  assert.equal(second.events.evicted.length, 1);
  assert.deepEqual((await journal(store, "ann", { marker }).j.openJournal()).evicted, null, "told once");
  // The whole database went (a fresh one opens): told with `whole`.
  const third = journal(new MemoryStore(), "ann", { marker });
  const whole = (await third.j.openJournal()).evicted;
  assert.deepEqual({ ...whole, dictations: whole.dictations.map((d) => d.dictationId) }, { whole: true, dictations: ["kept-2"] });
  // Another person's marks are theirs to be told.
  const bobStore = new MemoryStore();
  const bob = journal(bobStore, "bob", { marker });
  await say(bob.j, "bob-1", 0, 4);
  assert.deepEqual((await journal(new MemoryStore(), "ann", { marker }).j.openJournal()).evicted, null);
});

// covers: REQ-SANCHAY-007
test("the quota: warned at the soft cap, full at the hard cap, back as room frees; a new recording is refused when not ok", async () => {
  const disk = { usage: 10_000_000, quota: 100_000_000 };
  const events = [];
  const quota = new Quota({ estimate: async () => ({ ...disk }), persisted: true, softRatio: 0.5, hardBytes: 60_000_000, onEvent: (e) => events.push(e) });
  assert.equal(await quota.refresh(), "ok");
  await quota.mayStart();
  disk.usage = 55_000_000;
  assert.equal(await quota.refresh(), "quotaLow");
  await assert.rejects(quota.mayStart(), (error) => error.code === "quotaFull" && error.detail.softCapBytes === 50_000_000 && error.detail.hardCapBytes === 60_000_000);
  assert.equal(quota.mayWrite(), true, "a recording under way may still write");
  quota.wrote(5_000_000);
  assert.equal(quota.state, "quotaFull");
  assert.equal(quota.mayWrite(), false);
  quota.freed(2_000_000);
  disk.usage = 20_000_000;
  await quota.refresh();
  assert.deepEqual(events.map((e) => [e.kind, e.was]), [["quotaLow", "ok"], ["quotaFull", "quotaLow"], ["quotaLow", "quotaFull"], ["quotaOk", "quotaLow"]]);
  // With no quota known, only caps in bytes hold.
  const blind = new Quota({ estimate: async () => ({}), hardBytes: 1_000 });
  await blind.refresh();
  assert.equal(blind.state, "ok");
  blind.wrote(1_000);
  assert.equal(blind.state, "quotaFull");
});

// covers: REQ-SANCHAY-007
test("at the hard cap an open recording pauses at its sample with nothing dropped, and goes on once room frees", async () => {
  const disk = { usage: 10_000_000, quota: 100_000_000 };
  const quota = new Quota({ estimate: async () => ({ ...disk }), persisted: true, softRatio: 0.5, hardBytes: 60_000_000 });
  const store = new MemoryStore();
  const { j } = journal(store, "ann");
  const t = coordinatorWith(j, quota);
  await t.call({ t: "attach", dictationId: "v1", role: "speaker" });
  await t.call({ t: "attach", dictationId: "v2", role: "speaker" });
  const port = {};
  await t.call({ t: "speak", dictationId: "v1", port });
  // Room runs low while v1 speaks: warned, a new recording is refused, v1 goes on.
  disk.usage = 59_990_000;
  await quota.refresh();
  assert.deepEqual(t.journalEvents().map((e) => e.kind), ["quotaLow"]);
  await assert.rejects(t.call({ t: "speak", dictationId: "v2", port: {} }), (error) => error.code === "quotaFull" && error.detail.hardCapBytes === 60_000_000);
  let frames = 0;
  const FRAMES_MAX = 2_000; // a run that never pauses fails here, not by hanging
  while (frames < FRAMES_MAX && !t.inbox.some((m) => m.t === "stopCapture")) {
    const samples = new Int16Array(320);
    for (let k = 0; k < 320; k++) samples[k] = ((k * 7919 + frames) % 12_001) - 6_000;
    port.onEvent({ type: "frame", pcm: samples.buffer, samples: 320 });
    frames += 1;
    if (frames % 10 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  assert.ok(frames < FRAMES_MAX, "the capture paused at the hard cap");
  assert.equal(t.inbox.findLast((m) => m.t === "stopCapture").why, "quotaFull");
  await until(() => t.stateOf("v1")?.kind === "quotaFull");
  assert.equal(t.stateOf("v1").kind, "quotaFull");
  await j.queue;
  // Nothing dropped: every sample taken is kept, and reached the hub, in its parts.
  const taken = frames * 320;
  const kept = (await j.from("v1", 0, 0)).filter((r) => r.kind === "cut").reduce((sum, r) => sum + r.length, 0);
  assert.equal(kept, taken, "every sample is in a cut part on the device");
  await until(() => t.hub.record("v1").sound.reduce((sum, s) => sum + s.length, 0) === taken);
  assert.equal(t.hub.record("v1").sound.reduce((sum, s) => sum + s.length, 0), taken, "and at the hub");
  assert.ok(t.hub.record("v1").commands.some((c) => c.kind === "pause"));
  await assert.rejects(t.call({ t: "speak", dictationId: "v1", port: {} }), { code: "quotaFull" }, "no more writing at the hard cap");
  assert.ok((await j.kept()).length > 0, "the unconfirmed rows stay: nothing is evicted for room");
  // Room frees (the hub confirmed parts, or the app freed space): the speaking tab is asked to go on.
  disk.usage = 20_000_000;
  await quota.refresh();
  assert.ok(t.inbox.some((m) => m.t === "resumeWanted" && m.dictationId === "v1"));
  assert.equal(t.stateOf("v1").kind, "paused");
  await t.call({ t: "speak", dictationId: "v1", port: {} });
  assert.equal(t.stateOf("v1").kind, "speaking");
  assert.ok(t.hub.record("v1").commands.some((c) => c.kind === "unpause"));
  assert.deepEqual(t.journalEvents().map((e) => e.kind), ["quotaLow", "quotaFull", "quotaOk"]);
});

// covers: REQ-SANCHAY-009
test("storage that ends with the session (persistence refused, a small quota) is told once; everything still works", async () => {
  const events = [];
  const quota = new Quota({ estimate: async () => ({ usage: 0, quota: 120_000_000 }), persisted: false, onEvent: (e) => events.push(e) });
  await quota.refresh();
  await quota.refresh();
  assert.deepEqual(events.map((e) => [e.kind, e.reason, e.quotaBytes]), [["ephemeralStorage", "persistDeniedSmallQuota", 120_000_000]]);
  await quota.mayStart();
  for (const [persisted, size] of [[true, 120_000_000], [false, 50_000_000_000], [null, 120_000_000]]) {
    const quiet = [];
    await new Quota({ estimate: async () => ({ usage: 0, quota: size }), persisted, onEvent: (e) => quiet.push(e) }).refresh();
    assert.deepEqual(quiet, [], `persisted ${persisted}, quota ${size}`);
  }
});

// covers: REQ-SANCHAY-004
test("sign-out through the worker is refused typed, with what is kept, while anything is unsent", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann");
  const t = coordinatorWith(j);
  await say(j, "v1", 0, 1);
  await assert.rejects(t.call({ t: "signOut" }), (error) => error.code === "unsentKept" && error.detail.parts === 1 && error.detail.dictations === 1);
  const { dropped } = await t.call({ t: "signOut", discard: true });
  assert.deepEqual(dropped.map((d) => d.reason), ["discarded"]);
  assert.deepEqual(await t.call({ t: "rotateKey" }), { rotatedAtMs: 1_000 });
});

// covers: REQ-SANCHAY-010
test("Sanchay is importable on its own as the package's /sanchay subpath", async () => {
  const sanchay = await import("@fhr-den/symlab-shruti-browser/sanchay");
  assert.equal(sanchay.Sanchay, Journal);
  for (const name of ["Journal", "MemoryStore", "IdbStore", "IdbMarker", "Quota", "JournalError", "QuotaError", "finishedParts"]) assert.equal(typeof sanchay[name], "function", name);
});

/** As Ison's consumeCapture: reads the port, and answers a capture's end with "drained". */
function isonConsume(port, onEvent) {
  port.onmessage = ({ data }) => {
    onEvent(data);
    if (data.type === "end") port.postMessage({ type: "drained" });
  };
  return () => port.close();
}

/** As Ison's stop(): posts the end and waits for "drained", at most 5 s; how long it took. */
async function isonStop(port) {
  const began = Date.now();
  await new Promise((resolve) => {
    const timer = setTimeout(resolve, 5_000);
    port.onmessage = ({ data }) => {
      if (data?.type === "drained") {
        clearTimeout(timer);
        resolve();
      }
    };
    port.postMessage({ type: "end", sampleOffset: 0 });
  });
  port.close();
  return Date.now() - began;
}

test("a refused speak still answers its capture port's end at once: the page's stop never waits", async () => {
  const disk = { usage: 0, quota: 100_000_000 };
  const quota = new Quota({ estimate: async () => ({ ...disk }), persisted: true, softRatio: 0.5 });
  const t = coordinatorWith(new Journal(new MemoryStore(), { owner: "ann", bytesMax: 50_000_000, ageMaxMs: 3_600_000 }), quota, isonConsume);
  const inboxB = [];
  t.coordinator.addTab("b", (message) => inboxB.push(message));
  const callAs = async (tabId, message, inbox) => {
    const req = Math.random();
    await t.coordinator.fromTab(tabId, { ...message, req });
    const reply = inbox.findLast((m) => m.t === "reply" && m.req === req);
    if (!reply.ok) throw Object.assign(new Error(reply.error.message), { code: reply.error.code });
    return reply.value;
  };
  await t.call({ t: "attach", dictationId: "v1", role: "speaker" });
  await t.call({ t: "attach", dictationId: "v2", role: "speaker" });
  await callAs("b", { t: "attach", dictationId: "v1", role: "speaker" }, inboxB);
  const speaking = new MessageChannel();
  await t.call({ t: "speak", dictationId: "v1", port: speaking.port2 });
  const refusals = [
    // Another tab speaks into v1.
    ["speakerElsewhere", () => callAs("b", { t: "speak", dictationId: "v1", port: channel.port2 }, inboxB)],
    // v1 has the device's microphone.
    ["micElsewhere", () => t.call({ t: "speak", dictationId: "v2", port: channel.port2 })],
    // No such dictation here.
    ["ended", () => t.call({ t: "speak", dictationId: "none", port: channel.port2 })],
    // No room for a new recording.
    ["quotaFull", async () => {
      disk.usage = 60_000_000;
      await t.coordinator.fromTab("a", { t: "stopSpeaking", dictationId: "v1", req: 0 });
      return t.call({ t: "speak", dictationId: "v2", port: channel.port2 });
    }],
  ];
  let channel;
  for (const [code, refused] of refusals) {
    channel = new MessageChannel();
    await assert.rejects(refused(), { code });
    const took = await isonStop(channel.port1);
    assert.ok(took < 200, `${code}: stop took ${took} ms`);
  }
  speaking.port1.close();
});

// covers: REQ-SANCHAY-011
test("with no size or age limit given, no unconfirmed row is ever dropped for room or age", async () => {
  let now = 1_000;
  const dropped = [];
  const j = new Journal(new MemoryStore(), { owner: "ann" }, { now: () => now, onDropped: (d) => dropped.push(d), chunkSamples: 1_600 });
  await j.sound("d1", 0, 0, 0, new Int16Array(16_000));
  now += 400 * 86_400_000; // 400 days later
  await j.expire();
  assert.equal(dropped.length, 0);
  assert.ok((await j.kept()).length > 0, "the rows are still there");
});
