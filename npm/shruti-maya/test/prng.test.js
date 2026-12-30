import { test } from "node:test";
import assert from "node:assert/strict";
import { seeded, runSeed } from "../src/prng.js";

// covers: REQ-MAYA-002
test("a seed gives the same draws every time, and each purpose its own stream", () => {
  const a = seeded(42, "S5");
  const b = seeded(42, "S5");
  const draws = (g) => Array.from({ length: 64 }, () => g.u32());
  assert.deepEqual(draws(a), draws(b));
  assert.notDeepEqual(draws(seeded(42, "S5")), draws(seeded(43, "S5")));
  // A fork is independent: drawing more from one stream does not move another.
  const one = seeded(7, "x");
  const cut1 = one.fork("cut").int(0, 1_000_000);
  const two = seeded(7, "x");
  two.fork("sound").next();
  two.fork("sound").next();
  assert.equal(two.fork("cut").int(0, 1_000_000), cut1);
  // Bounds and the run seeds of a scenario run several times.
  const g = seeded(1);
  for (let i = 0; i < 1000; i++) {
    const n = g.int(-3, 5);
    assert.ok(n >= -3 && n <= 5);
    const f = g.next();
    assert.ok(f >= 0 && f < 1);
  }
  assert.equal(runSeed(1, "S5", 3), runSeed(1, "S5", 3));
  assert.notEqual(runSeed(1, "S5", 3), runSeed(1, "S5", 4));
  assert.throws(() => seeded(-1), RangeError);
  assert.throws(() => seeded(2 ** 32), RangeError);
});
