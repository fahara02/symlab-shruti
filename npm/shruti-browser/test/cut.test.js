import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Cutter, checkCutPolicy, speechLike } from "../src/cut.js";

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
      const policy = { ...vectors.policy, ...c.policy };
      const cutter = new Cutter(policy, vectors.detector, vectors.rate);
      const cuts = [];
      for (let at = 0; at < samples.length; at += piece) cuts.push(...cutter.push(samples.subarray(at, at + piece)));
      const last = cutter.end();
      if (last) cuts.push(last);
      const got = cuts.map((k) => [k.partStart, k.length, k.voiced, k.voicedFrames, k.frames, k.why]);
      assert.deepEqual(got, c.cuts, `${c.name}, pieces of ${piece}`);
    }
  }
});

test("a policy out of bounds is named field by field", () => {
  assert.deepEqual(checkCutPolicy(vectors.policy), []);
  assert.ok(checkCutPolicy({ ...vectors.policy, hardMaxMs: 1000 }).some((p) => p.startsWith("hardMaxMs")));
  assert.ok(checkCutPolicy({ ...vectors.policy, breathMs: 2.5 }).some((p) => p.startsWith("breathMs")));
  assert.ok(checkCutPolicy({ ...vectors.policy, lookBackMarginMs: 1001 }).some((p) => p.startsWith("lookBackMarginMs")));
  assert.deepEqual(checkCutPolicy({ ...vectors.policy, lookBackMarginMs: 1000 }), []);
  assert.deepEqual(checkCutPolicy({ ...vectors.policy, leadInMs: 500 }), []);
  assert.ok(checkCutPolicy({ ...vectors.policy, leadInMs: 501 }).some((p) => p.startsWith("leadInMs")));
  assert.ok(checkCutPolicy({ ...vectors.policy, minPartMs: 200, softMaxMs: 200, leadInMs: 200 }).some((p) => p.startsWith("leadInMs")));
  assert.deepEqual(checkCutPolicy({ ...vectors.policy, voicedRule: "share" }), []);
  assert.ok(checkCutPolicy({ ...vectors.policy, voicedRule: "most" }).some((p) => p.startsWith("voicedRule")));
});

test('under "share" voiced is speech-like: at least one frame in twenty a voice', () => {
  assert.equal(speechLike(15, 75), true);
  assert.equal(speechLike(1, 20), true);
  assert.equal(speechLike(1, 21), false);
  assert.equal(speechLike(0, 1), false);
  const silence = vectors.cases.find((c) => c.name === "pure silence for 20 s");
  assert.deepEqual(silence.cuts.map((k) => [k[2], k[5]]), [[false, "silence"], [false, "silence"], [false, "end"]]);
});
