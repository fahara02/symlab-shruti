import { test } from "node:test";
import assert from "node:assert/strict";
import { Journal, MemoryStore, finishedParts } from "../src/journal.js";

const keyFor = () => crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);

function journal(store, owner, key, extra = {}) {
  const dropped = [];
  const j = new Journal(
    store,
    { owner, key: async () => key, bytesMax: extra.bytesMax ?? 10_000_000, ageMaxMs: 3_600_000 },
    { onDropped: (d) => dropped.push(d), now: extra.now ?? (() => 1_000), chunkSamples: 1_600 },
  );
  return { j, dropped };
}

const pcm = (n, value) => new Int16Array(n).fill(value);

test("sound is sent again from the asked place, sealed, with the same parts", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", await keyFor());
  for (let i = 0; i < 5; i++) await j.sound("d1", 0, 0, i * 800, pcm(800, i + 1));
  await j.cut("d1", 0, 0, 4_000, true);
  await j.sound("d1", 1, 4_000, 0, pcm(500, 9));
  await j.cut("d1", 1, 4_000, 500, true);
  for (const row of await store.list()) {
    if (row.kind === "sound") assert.ok(new Uint8Array(row.sealed).some((b) => b !== 0 && b !== 1 && b !== 2 && b !== 3), "sealed, not the plain samples");
    assert.equal("pcm" in row, false, "no plain sound in a row");
  }
  const again = await j.from("d1", 0, 1_600);
  assert.deepEqual(again.map((x) => [x.kind, x.part, x.kind === "sound" ? x.offset : x.length]), [
    ["sound", 0, 1_600],
    ["sound", 0, 3_200],
    ["cut", 0, 4_000],
    ["sound", 1, 0],
    ["cut", 1, 500],
  ]);
  assert.equal(again[0].pcm[0], 3);
});

test("a finished part's rows go; the others stay", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", await keyFor());
  await j.sound("d1", 0, 0, 0, pcm(400, 1));
  await j.cut("d1", 0, 0, 400, true);
  await j.sound("d1", 1, 400, 0, pcm(400, 2));
  await j.cut("d1", 1, 400, 400, true);
  await j.finished("d1", finishedParts({ kind: "phrase", phrase: { part: 0 } }));
  const kept = await j.kept();
  assert.deepEqual(kept.map((k) => [k.dictationId, k.parts]), [["d1", 1]]);
  assert.deepEqual(finishedParts({ kind: "missing", missing: { part: 2, last: 4 } }), [2, 3, 4]);
});

test("another person can neither read, send nor purge the rows", async () => {
  const store = new MemoryStore();
  const ann = journal(store, "ann", await keyFor());
  await ann.j.sound("d1", 0, 0, 0, pcm(400, 1));
  await ann.j.cut("d1", 0, 0, 400, true);
  const bob = journal(store, "bob", await keyFor());
  assert.deepEqual(await bob.j.from("d1", 0, 0), []);
  assert.deepEqual(await bob.j.kept(), []);
  await assert.rejects(bob.j.purgeOwner("ann"), { code: "wrongOwner" });
  assert.equal((await ann.j.kept()).length, 1);
  // A row of Ann's moved under Bob's name does not open with Bob's key, nor with Ann's.
  const row = (await store.list()).find((r) => r.kind === "sound");
  await assert.rejects(bob.j.unseal({ ...row, owner: "bob" }));
  await assert.rejects(ann.j.unseal({ ...row, part: 7 }));
});

test("rows past their age and past the room are dropped with a report", async () => {
  const store = new MemoryStore();
  let now = 0;
  const { j, dropped } = journal(store, "ann", await keyFor(), { now: () => now, bytesMax: 1_000_000 });
  await j.sound("old", 0, 0, 0, pcm(1_600, 1));
  now = 10_000_000;
  await j.expire();
  assert.deepEqual(dropped.map((d) => [d.dictationId, d.reason]), [["old", "age"]]);
  // Room: two dictations of about 0.6 MB each cannot both stay in 1 MB.
  await j.sound("a", 0, 0, 0, pcm(300_000, 1));
  now += 1;
  await j.sound("b", 0, 0, 0, pcm(300_000, 2));
  assert.deepEqual(dropped.slice(1).map((d) => [d.dictationId, d.reason]), [["a", "room"]]);
  await j.purgeOwner("ann");
  assert.equal(dropped.at(-1).reason, "ownerPurged");
  assert.deepEqual(await j.kept(), []);
});

test("a gone dictation's rows move, sealed again, to the one made in its place", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", await keyFor());
  await j.sound("old", 3, 9_000, 0, pcm(400, 4));
  await j.cut("old", 3, 9_000, 400, true);
  assert.deepEqual(await j.rehome("old", "new"), { rows: 2, partShift: 3, startShift: 9_000 });
  assert.deepEqual(await j.from("old", 0, 0), []);
  const again = await j.from("new", 0, 0);
  assert.deepEqual(again.map((x) => [x.kind, x.part, x.partStart]), [["sound", 0, 0], ["cut", 0, 0]]);
  assert.equal(again[0].pcm[0], 4);
});

test("room is made only from this person's rows; another's are never evicted", async () => {
  const store = new MemoryStore();
  const ann = journal(store, "ann", await keyFor(), { bytesMax: 1_000_000 });
  await ann.j.sound("a", 0, 0, 0, pcm(400_000, 1));
  const bob = journal(store, "bob", await keyFor(), { bytesMax: 1_000_000 });
  await assert.rejects(bob.j.sound("b", 0, 0, 0, pcm(400_000, 2)), { code: "room" });
  assert.equal((await ann.j.kept()).length, 1, "Ann's rows stay");
});

/** A store whose list() can be held, as a large IndexedDB read takes its time. */
function slowStore() {
  const store = new MemoryStore();
  const list = store.list.bind(store);
  const waiting = [];
  store.hold = false;
  store.list = async () => {
    const rows = await list();
    if (store.hold) await new Promise((resolve) => waiting.push(resolve));
    return rows;
  };
  store.release = () => {
    store.hold = false;
    for (const go of waiting.splice(0)) go();
  };
  return store;
}

test("a part finished while the index is read again (the kept list, a resend) still loses its rows", async () => {
  const store = slowStore();
  const { j } = journal(store, "ann", await keyFor());
  await j.sound("d1", 0, 0, 0, pcm(1_600, 1));
  await j.cut("d1", 0, 0, 1_600, true);
  // The host asks for the kept list (the store is read again) just as the phrase arrives.
  store.hold = true;
  const kept = j.kept();
  const released = j.finished("d1", [0]);
  await new Promise((resolve) => setTimeout(resolve, 10));
  store.release();
  await Promise.all([kept, released]);
  assert.deepEqual((await store.list()).map((r) => `${r.part}@${r.offset}:${r.kind}`), [], "no row of the finished part stays");
  assert.deepEqual(await j.kept(), []);
});

test("a resync heals only the parts the hub finished; a part it has not finished is never dropped", async () => {
  const store = new MemoryStore();
  const { j, dropped } = journal(store, "ann", await keyFor());
  await j.finished("d1", [0]);
  // A row of part 0 turns up after the hub finished it (written by another worker, say).
  await store.put({ key: "x", owner: "ann", dictationId: "d1", part: 0, partStart: 0, offset: 0, kind: "sound", atMs: 1_000, bytes: 10 });
  await j.sound("d1", 1, 400, 0, pcm(400, 2));
  await j.cut("d1", 1, 400, 400, true);
  assert.equal(await j.heal("d1"), 1);
  assert.deepEqual((await store.list()).map((r) => [r.part, r.kind]), [[1, "sound"], [1, "cut"]]);
  assert.deepEqual(await j.heal("d2"), 0, "a dictation the hub said nothing of is left alone");
  assert.deepEqual(dropped, []);
  // Sound of a finished part is not written again.
  await j.sound("d1", 0, 0, 0, pcm(1_600, 3));
  assert.deepEqual((await store.list()).filter((r) => r.part === 0), []);
});

test("a discarded part keeps only the word discard, sent again until the hub says it is discarded", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", await keyFor());
  await j.sound("d1", 0, 0, 0, pcm(300, 1));
  await j.discard("d1", 0, 0);
  assert.deepEqual(await j.from("d1", 0, 0), [{ kind: "discard", part: 0, partStart: 0 }]);
  await j.flushAll("d1");
  assert.deepEqual((await store.list()).map((r) => r.kind), ["discard"], "its sound is not kept");
  await j.finished("d1", finishedParts({ kind: "discarded", part: 0 }));
  assert.deepEqual(await j.kept(), []);
});

// covers: REQ-SANCHAY-013
test("a discard row keeps its range and why through a reload and a re-home", async () => {
  const store = new MemoryStore();
  const key = await keyFor();
  const { j } = journal(store, "ann", key);
  await j.discard("old", 2, 32_000, 24_000, "silent");
  await j.discard("old", 3, 56_000, 1_200, "short");
  const reloaded = journal(store, "ann", key).j;
  assert.deepEqual(await reloaded.from("old", 0, 0), [
    { kind: "discard", part: 2, partStart: 32_000, length: 24_000, why: "silent" },
    { kind: "discard", part: 3, partStart: 56_000, length: 1_200, why: "short" },
  ]);
  await reloaded.rehome("old", "new");
  assert.deepEqual(await reloaded.from("new", 0, 0), [
    { kind: "discard", part: 0, partStart: 0, length: 24_000, why: "silent" },
    { kind: "discard", part: 1, partStart: 24_000, length: 1_200, why: "short" },
  ]);
});

test("a re-home moves the open part's numbers with the kept rows, and leaves finished parts behind", async () => {
  const store = new MemoryStore();
  const { j } = journal(store, "ann", await keyFor());
  await j.sound("old", 4, 8_000, 0, pcm(400, 1));
  await j.cut("old", 4, 8_000, 400, true);
  await j.finished("old", [4]);
  // Nothing kept but the open part 6 at sample 9_000: it becomes part 0 at sample 0.
  assert.deepEqual(await j.rehome("old", "new", { part: 6, start: 9_000 }), { rows: 0, partShift: 6, startShift: 9_000 });
  assert.deepEqual(await store.list(), []);
});

// covers: REQ-SERVE-053
test("a moved cut row remembers where its part was first cut, through a reload and a second re-home", async () => {
  const store = new MemoryStore();
  const key = await keyFor();
  const { j } = journal(store, "ann", key);
  await j.sound("old", 3, 9_000, 0, pcm(800, 1));
  await j.cut("old", 3, 9_000, 800, true, { label: "guest-1" });
  await j.sound("old", 4, 9_800, 0, pcm(400, 2));
  await j.cut("old", 4, 9_800, 400, true);
  await j.sound("old", 5, 10_200, 0, pcm(300, 3)); // open: no cut yet
  await j.finished("old", [3]);
  await j.rehome("old", "mid");
  // The page reloads: a new journal over the same store sends the cut with its origin.
  const reloaded = journal(store, "ann", key).j;
  const cuts = (await reloaded.from("mid", 0, 0)).filter((row) => row.kind === "cut");
  assert.deepEqual(cuts.map((row) => [row.part, row.mark]), [[0, { rehomedFrom: { dictationId: "old", part: 4 } }]]);
  // The open part is cut in the new dictation: it was never cut elsewhere.
  await reloaded.cut("mid", 1, 400, 300, true, { saidAtMs: 5 });
  await reloaded.rehome("mid", "new");
  const again = (await reloaded.from("new", 0, 0)).filter((row) => row.kind === "cut");
  assert.deepEqual(again.map((row) => [row.part, row.mark]), [
    [0, { rehomedFrom: { dictationId: "old", part: 4 } }],
    [1, { saidAtMs: 5, rehomedFrom: { dictationId: "mid", part: 1 } }],
  ]);
});
