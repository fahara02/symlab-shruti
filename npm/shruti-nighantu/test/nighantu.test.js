import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  DEFAULT_SETTINGS, Lexicon, MAX_ALIASES, MAX_TERM_CHARS, MAX_TERMS, MAX_TEXT_WORDS, MAX_UNIT_CHARS, MAX_UNITS,
  NighantuError, soundKey, transliterate,
} from "../index.js";

const vectors = JSON.parse(
  readFileSync(new URL("../../../crates/shruti-nighantu/tests/vectors.json", import.meta.url)),
);

test("the port finds every vector exactly as the crate", () => {
  const lexicons = Object.fromEntries(
    Object.entries(vectors.lexicons).map(([name, { units, terms }]) => [name, new Lexicon(terms, { units })]),
  );
  for (const c of vectors.cases) {
    assert.deepEqual(lexicons[c.lexicon].find(c.text, c.settings), c.proposals, c.name);
  }
});

test("transliterations and sound keys are the crate's", () => {
  for (const [text, latin, key] of vectors.keys) {
    assert.equal(transliterate(text), latin, text);
    assert.equal(soundKey(text), key, text);
  }
});

test("the order of the terms changes nothing", () => {
  const terms = vectors.lexicons.main.terms;
  const reversed = new Lexicon([...terms].reverse());
  const given = new Lexicon(terms);
  for (const c of vectors.cases.filter((c) => c.lexicon === "main")) {
    assert.deepEqual(reversed.find(c.text, c.settings), given.find(c.text, c.settings), c.name);
  }
  assert.deepEqual(reversed.terms, given.terms);
});

test("defaults, partial settings and the text left unchanged", () => {
  const lexicon = new Lexicon(vectors.lexicons.main.terms);
  assert.equal(DEFAULT_SETTINGS.minScorePermille, 600);
  const text = "the gearbx hums";
  const [found] = lexicon.find(text);
  assert.equal(found.heard, text.slice(found.span[0], found.span[1]));
  assert.equal(found.kind, "edit");
  assert.equal(found.distance, 1);
  assert.deepEqual(lexicon.find(text, { layers: { edit: false, phonetic: false } }), []);
});

test("lists and texts past the limits are refused", () => {
  const code = (thunk) => {
    try {
      thunk();
    } catch (error) {
      assert.ok(error instanceof NighantuError);
      return error.code;
    }
    return "none";
  };
  const term = (id, text, aliases = []) => ({ id, text, aliases });
  assert.equal(code(() => new Lexicon(Array(MAX_TERMS + 1).fill(term("x", "x")))), "TOO_MANY_TERMS");
  assert.equal(code(() => new Lexicon([term("a", "Dhaka"), term("", "Sylhet")])), "EMPTY_ID");
  assert.equal(code(() => new Lexicon([term("a", "Dhaka"), term("a", "Sylhet")])), "DUPLICATE_ID");
  assert.equal(code(() => new Lexicon([term("a", "Dhaka", Array(MAX_ALIASES + 1).fill("b"))])), "TOO_MANY_ALIASES");
  assert.equal(code(() => new Lexicon([term("a", "x".repeat(MAX_TERM_CHARS + 1))])), "TOO_LONG");
  assert.equal(code(() => new Lexicon([term("a", "- -")])), "EMPTY_SPELLING");
  assert.equal(code(() => new Lexicon([term("a", "a b c d e f g")])), "TOO_MANY_WORDS");
  const lexicon = new Lexicon([term("a", "Dhaka")]);
  assert.equal(code(() => lexicon.find(Array(MAX_TEXT_WORDS + 1).fill("wind").join(" "))), "TEXT_TOO_LONG");
  assert.equal(code(() => new Lexicon([], { units: Array(MAX_UNITS + 1).fill("u") })), "TOO_MANY_UNITS");
  for (const bad of ["", "two words", "9x", "u".repeat(MAX_UNIT_CHARS + 1)]) {
    assert.equal(code(() => new Lexicon([], { units: [bad] })), "BAD_UNIT", bad);
  }
  assert.throws(() => new Lexicon([{ id: "a", text: "Dhaka", prior: -1 }]), TypeError);
});

test("numbers are attached and never matched loosely", () => {
  const lexicon = new Lexicon([{ id: "part-turbine-7", text: "Turbine-7" }], { units: ["rev"] });
  const [found] = lexicon.find("turbine-7 3 rev");
  assert.deepEqual(found.attached.map((a) => [a.text, a.kind]), [["3", "number"], ["rev", "unit"]]);
  assert.deepEqual(lexicon.find("turbine 8"), []);
});
