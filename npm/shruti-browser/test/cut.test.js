import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Cutter, checkCutPolicy } from "../src/cut.js";

const vectors = JSON.parse(readFileSync(new URL("../../../crates/shruti-cut/tests/vectors.json", import.meta.url)));

/** The crate's test generator: a 32-bit linear congruential one. */
function sound(stretches, seed, rate) {
  let state = seed >>> 0;
  const out = [];
  for (const [voice, ms] of stretches) {
    const count = Math.floor((ms * rate) / 1000);
    const size = voice ? 6000 : 120;
    for (let i = 0; i < count; i++) {
      state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
      out.push(((state >>> 17) % (size * 2 + 1)) - size);
    }
  }
  return Int16Array.from(out);
}

test("the port cuts exactly as the crate, however the sound is split", () => {
  for (const c of vectors.cases) {
    const samples = sound(c.stretches, c.seed, vectors.rate);
    for (const piece of [1, 7, 320, 333, 4096, samples.length]) {
      const policy = c.lookBackMarginMs === undefined ? vectors.policy : { ...vectors.policy, lookBackMarginMs: c.lookBackMarginMs };
      const cutter = new Cutter(policy, vectors.detector, vectors.rate);
      const cuts = [];
      for (let at = 0; at < samples.length; at += piece) cuts.push(...cutter.push(samples.subarray(at, at + piece)));
      const last = cutter.end();
      if (last) cuts.push(last);
      assert.deepEqual(cuts.map((k) => [k.partStart, k.length, k.voiced, k.why]), c.cuts, `${c.name}, pieces of ${piece}`);
    }
  }
});

test("a policy out of bounds is named field by field", () => {
  assert.deepEqual(checkCutPolicy(vectors.policy), []);
  assert.ok(checkCutPolicy({ ...vectors.policy, hardMaxMs: 1000 }).some((p) => p.startsWith("hardMaxMs")));
  assert.ok(checkCutPolicy({ ...vectors.policy, breathMs: 2.5 }).some((p) => p.startsWith("breathMs")));
  assert.ok(checkCutPolicy({ ...vectors.policy, lookBackMarginMs: 1001 }).some((p) => p.startsWith("lookBackMarginMs")));
  assert.deepEqual(checkCutPolicy({ ...vectors.policy, lookBackMarginMs: 1000 }), []);
});
