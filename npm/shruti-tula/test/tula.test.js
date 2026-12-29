import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  Corpus, MAX_WORDS, TulaError, cer, keyterms, normalise, permille, ratioValue, score, scoreCounts,
} from "../index.js";

const vectors = JSON.parse(readFileSync(new URL("../../../crates/shruti-tula/tests/vectors.json", import.meta.url)));

test("the port scores every vector exactly as the crate", () => {
  for (const c of vectors.cases) {
    const s = c.normaliser;
    assert.deepEqual([normalise(c.reference, s), normalise(c.hypothesis, s)], c.normalised, c.name);
    const w = score(c.reference, c.hypothesis, s);
    assert.deepEqual([w.substitutions, w.deletions, w.insertions, w.wordsRef, w.wordsHyp], c.wer, c.name);
    assert.equal(w.werPermille, c.werPermille, c.name);
    assert.deepEqual(w.alignment, c.alignment, c.name);
    const counted = scoreCounts(c.reference, c.hypothesis, s);
    assert.deepEqual([counted.substitutions, counted.deletions, counted.insertions], c.wer.slice(0, 3), c.name);
    const ch = cer(c.reference, c.hypothesis, s);
    assert.deepEqual([ch.substitutions, ch.deletions, ch.insertions, ch.charsRef, ch.charsHyp], c.cer, c.name);
    assert.equal(ch.cerPermille, c.cerPermille, c.name);
    const k = keyterms(c.reference, c.hypothesis, c.terms, s);
    assert.deepEqual(
      { expected: k.expected, found: k.found, missed: k.missed, falseAlarms: k.falseAlarms },
      c.keyterms,
      c.name,
    );
  }
});

test("rates, limits and the corpus", () => {
  assert.equal(permille({ part: 1, whole: 16 }), 63);
  assert.equal(ratioValue({ part: 3, whole: 0 }), Infinity);
  const long = Array(MAX_WORDS + 1).fill("wind").join(" ");
  assert.throws(() => score(long, "wind"), (e) => e instanceof TulaError && e.code === "TOO_LONG");
  const corpus = new Corpus(2);
  corpus.add("long", score("one two three four five six seven eight nine ten", "one two"));
  corpus.add("short", score("rain today", "train to day"));
  corpus.add("tie", score("rain today", "train to day"));
  corpus.add("quiet", score("", "hum"));
  assert.deepEqual(corpus.wer(), { part: 15, whole: 14 });
  assert.deepEqual(corpus.worst.map((w) => w.id), ["quiet", "short"]);
});

test("the command line scores a folder and a JSONL file", () => {
  const folder = mkdtempSync(join(tmpdir(), "tula-"));
  try {
    writeFileSync(join(folder, "a.json"), JSON.stringify({ id: "a", reference: "the train to New York", hypothesis: "the train to new work", keyterms: ["New York"] }));
    writeFileSync(join(folder, "b.jsonl"), `${JSON.stringify({ id: "b", reference: "আজ বৃষ্টি হবে।", hypothesis: "আজ বৃষ্টি হবে" })}\n`);
    const bin = fileURLToPath(new URL("../bin/tula.js", import.meta.url));
    const out = JSON.parse(execFileSync(process.execPath, [bin, folder, "--json"], { encoding: "utf8" }));
    assert.deepEqual(out.utterances.map((u) => u.id), ["a", "b"]);
    assert.equal(out.utterances[0].words.werPermille, 200);
    assert.deepEqual(out.utterances[0].keyterms.missed, ["New York"]);
    assert.deepEqual(out.corpus.wer, { part: 1, whole: 8 });
    assert.equal(out.corpus.werPermille, 125);
    const text = execFileSync(process.execPath, [bin, join(folder, "b.jsonl")], { encoding: "utf8" });
    assert.match(text, /WER 0\.0%/);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
