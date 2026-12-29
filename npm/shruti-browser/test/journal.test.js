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
