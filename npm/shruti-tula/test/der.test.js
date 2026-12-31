import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  DerError, der, derErrors, derPermille, derPlus, parseRttm, secondsToSamples,
} from "../index.js";

const at = (name) => new URL(`../../../crates/shruti-tula/tests/der/${name}`, import.meta.url);
const vectors = JSON.parse(readFileSync(at("vectors.json"), "utf8"));
const segments = (list) => list.map(([start, end, speaker]) => ({ start, end, speaker }));

const summary = (d) => ({
  scored: d.scored,
  missed: d.missed,
  falseAlarm: d.falseAlarm,
  confusion: d.confusion,
  permille: derPermille(d),
  mapping: d.mapping,
});

// covers: REQ-SPEAKERS-010
test("the port scores every DER vector exactly as kantha-core", () => {
  const rate = vectors.sampleRate;
  let corpus = null;
  for (const c of vectors.rttm) {
    const options = { file: c.file, sampleRate: rate };
    const read = (name) => parseRttm(readFileSync(at(name), "utf8"), options);
    const settings = { collarSamples: c.collarSamples, skipOverlap: c.skipOverlap };
    const d = der(read(c.reference), read(c.hypothesis), settings);
    assert.deepEqual(summary(d), c.expected, c.name);
    corpus = corpus === null ? d : derPlus(corpus, d);
  }
  assert.equal(vectors.rttm.length, 4);
  const errors = derErrors(corpus);
  const totals = { scored: corpus.scored, errors, permille: derPermille(corpus) };
  assert.deepEqual(totals, vectors.corpus.expected);
  for (const c of vectors.segments) {
    const settings = { collarSamples: c.collarSamples, skipOverlap: c.skipOverlap };
    const run = () => der(segments(c.reference), segments(c.hypothesis), settings);
    if (c.expected.error) {
      assert.throws(run, (e) => e instanceof DerError && e.kind === c.expected.error, c.name);
    } else {
      assert.deepEqual(summary(run()), c.expected, c.name);
    }
  }
  for (const c of vectors.rttmErrors) {
    const run = () => parseRttm(c.text, { file: c.file, sampleRate: c.sampleRate });
    assert.throws(run, (e) => {
      assert.ok(e instanceof DerError && e.kind === "badRttm", c.name);
      assert.deepEqual({ line: e.line, problem: e.problem }, c.error, c.name);
      return true;
    });
  }
});

test("seconds are read as text, half up, with no floating point", () => {
  assert.equal(secondsToSamples("1.25", 16000), 20000);
  assert.equal(secondsToSamples("0.00003125", 16000), 1);
  assert.equal(secondsToSamples("0.1", 44100), 4410);
  assert.equal(secondsToSamples("3", 8000), 24000);
  assert.equal(secondsToSamples("1.", 8000), 8000);
  assert.equal(secondsToSamples(".5", 8000), null);
  assert.equal(secondsToSamples("1.0000000001", 8000), null);
  assert.equal(secondsToSamples("-1", 16000), null);
  assert.equal(secondsToSamples("1e3", 16000), null);
  assert.equal(secondsToSamples("9999999999.999999999", 4294967295), null);
  assert.equal(secondsToSamples("9999999999", 1000000), 9999999999000000n);
});

test("RTTM lines become segments, filtered by file", () => {
  const text = ";; a comment\n"
    + "SPKR-INFO talk 1 <NA> <NA> <NA> unknown alice <NA> <NA>\n"
    + "SPEAKER talk 1 0.000 2.5 <NA> <NA> alice <NA> <NA>\n"
    + "SPEAKER other 1 9 1 <NA> <NA> carol <NA> <NA>\r\n"
    + "\n"
    + "SPEAKER talk 1 2.5 0.25 <NA> <NA> bob <NA> <NA>\n";
  assert.equal(parseRttm(text, { sampleRate: 16000 }).length, 3);
  const talk = parseRttm(text, { file: "talk", sampleRate: 16000 });
  assert.deepEqual(talk[1], { start: 40000, end: 44000, speaker: "bob" });
});

test("the mapping is the best one-to-one, not the greedy one", () => {
  // The 10/9/9/1 table: a shares 10 with x and 9 with y; b shares 9 with x and 1 with y.
  // Greedy takes a-x (10) and b-y (1): 11. The best is a-y and b-x: 18.
  const reference = segments([[0, 10, "a"], [10, 19, "a"], [19, 28, "b"], [28, 29, "b"]]);
  const hypothesis = segments([[0, 10, "x"], [10, 19, "y"], [19, 28, "x"], [28, 29, "y"]]);
  const d = der(reference, hypothesis);
  assert.deepEqual(d.mapping, [["a", "y"], ["b", "x"]]);
  assert.equal(d.confusion, 11);
  // More hypothesis speakers than reference ones: mapped through the transpose.
  const wide = der(segments([[0, 8, "a"]]), segments([[0, 1, "p"], [1, 6, "q"], [6, 8, "r"]]));
  assert.deepEqual(wide.mapping, [["a", "q"]]);
});

test("rates, sums and refusals", () => {
  const one = der(segments([[0, 2000, "a"]]), segments([[1, 2000, "x"]]));
  const sum = derPlus(one, der(segments([[0, 2000, "a"]]), segments([[0, 2000, "a"]])));
  assert.deepEqual([sum.scored, derErrors(sum), sum.mapping], [4000, 1, []]);
  assert.equal(derPermille({ scored: 2, missed: 3, falseAlarm: 0, confusion: 0 }), 1500);
  const bad = () => der(segments([[0, 10, "a"]]), segments([[0, 5, "two words"]]));
  assert.throws(bad, (e) => e.kind === "badSegment" && e.reference === false && e.index === 0);
  const far = 2 ** 53;
  const big = der([{ start: 0n, end: BigInt(far) * 2n, speaker: "a" }], []);
  assert.equal(big.missed, BigInt(far) * 2n);
  assert.equal(derPermille(big), 1000);
});
