/**
 * Playing back what was said: word times made from a model's tokens, the page's bounded tape, and the engine
 * placing those times on its clock, in Node without a browser.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { Dictation } from "../../npm/shruti/index.js";
import { wordTimes } from "../src/hearing/word-times.js";
import { Tape } from "../src/sound/tape.js";
import { settingsFor } from "../src/settings.js";

test("word times come from the tokens that start words, one per word", () => {
  const times = wordTimes("no loose bolts", ["▁NO", "▁LOOSE", "▁BOL", "TS"], [0.12, 0.5, 0.9, 1.1], 1600);
  assert.deepEqual(times, [
    { startMs: 120, endMs: 500 },
    { startMs: 500, endMs: 900 },
    { startMs: 900, endMs: 1600 },
  ]);
});

test("no word times when the tokens do not make the words of the text", () => {
  assert.equal(wordTimes("two words", ["▁TWO"], [0.1], 1000), undefined, "fewer word starts than words");
  assert.equal(wordTimes("one", ["▁ONE", "▁MORE"], [0.1, 0.4], 1000), undefined, "more word starts than words");
  assert.equal(wordTimes("one", undefined, undefined, 1000), undefined, "a model that gives no times");
  assert.equal(wordTimes("a b", ["▁A", "▁B"], [0.5, 0.2], 1000), undefined, "times that go back");
  assert.equal(wordTimes("a b", ["▁A", "▁B"], [0.1], 1000), undefined, "a time missing");
  assert.equal(wordTimes("", [], [], 1000), undefined, "no words");
});

test("a word time never runs past the end of the clip", () => {
  assert.deepEqual(wordTimes("late", ["▁LATE"], [2.5], 2000), [{ startMs: 2000, endMs: 2000 }]);
});

test("the tape gives back sound by its place on the clock, and only what it still holds", () => {
  const tape = new Tape(1); // 16 000 samples
  const pcm = Int16Array.from({ length: 8_000 }, (_, index) => index % 100);
  tape.write(pcm, 4_000);
  assert.deepEqual(Array.from(tape.read(4_000, 4_010)), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
  assert.equal(tape.read(11_000, 13_000), undefined, "past the newest sound");
  tape.write(new Int16Array(16_000), 12_000); // the tape now ends at 28 000 and holds from 12 000
  assert.equal(tape.read(4_000, 4_010), undefined, "overwritten sound is not given back as if it were the old");
  assert.equal(tape.read(12_000, 12_010).length, 10);
  tape.clear();
  assert.equal(tape.read(12_000, 12_010), undefined, "a cleared tape holds nothing");
});

test("the engine puts a hearing's word times on its clock, so a slip can find its sound", () => {
  const settings = settingsFor({ recognisers: ["first"], secondHearing: false, liveWords: false });
  const { dictation } = Dictation.start(settings, 0);
  try {
    const partStart = 32_000;
    const pcm = new Int16Array(16_000);
    for (let offset = 0; offset < pcm.length; offset += 320) {
      dictation.sound(10, 0, partStart, offset, pcm.subarray(offset, offset + 320));
    }
    const step = dictation.step(20, { kind: "cut", part: 0, partStart, length: pcm.length });
    const wish = step.wishes.find((candidate) => candidate.kind === "hear");
    assert.ok(wish, "the part is to be heard");
    const answer = { kind: "heardTimed", text: "left side", times: [{ startMs: 100, endMs: 400 }, { startMs: 400, endMs: 900 }] };
    const heard = dictation.step(30, { kind: "result", wish: wish.id, answer });
    const phrase = heard.events.find((event) => event.kind === "phrase")?.phrase;
    assert.ok(phrase, "the phrase is committed");
    assert.deepEqual(phrase.times, [
      { from: partStart + 1_600, to: partStart + 6_400 },
      { from: partStart + 6_400, to: partStart + 14_400 },
    ]);
  } finally {
    dictation.free();
  }
});

test("the lab's English settings are valid, and keep only \"scratch that\" as a command", async () => {
  const { checkSettings } = await import("../../npm/shruti/index.js");
  const settings = settingsFor({ recognisers: ["first"], secondHearing: false, liveWords: false });
  assert.deepEqual(checkSettings(settings), []);
  // A wish may well start with "no" ("no more late nights"): no spoken correction may take it.
  assert.equal(settings.languages[0].patterns, undefined);
  assert.deepEqual(settings.languages[0].commands.map((command) => command.phrase), ["scratch that"]);
});

test("readiness lines and the history read in plain words", async () => {
  const { signLines, historyLine } = await import("../src/ui/sign.js");
  const readiness = { ready: false, broken: false, questions: [1], toConfirm: [3, 4], notPlaced: [], shownNotPlaced: [9], instructions: [2], notHeard: [], missing: [], beingHeard: [], awaited: null };
  assert.deepEqual(signLines(readiness), ["1 question to answer", "2 slips to confirm", "1 run of words not placed"]);
  assert.equal(historyLine({ kind: "spoken", seq: 3, at: 10, part: 1, command: "correctLast" }), "You said a command: “correct the last word”.");
  assert.equal(historyLine({ kind: "corrected", seq: 4, at: 10, target: {}, replaced: "left", with: "right" }), "You corrected “left” to “right”.");
  assert.equal(
    historyLine({ kind: "asked", seq: 5, at: 10, question: 1, questionKind: "heardDifferently", part: 0, options: ["left", "right"], recommended: 1 }),
    "Asked: “left” or “right”? (two of three hearings say “right”)",
  );
});

test("a slip settled in the same place reads as confirmed, not as a repeat", async () => {
  const { historyLines } = await import("../src/ui/sign.js");
  const place = { kind: "field", field: "side", row: 0 };
  const lines = historyLines([
    { kind: "placed", seq: 1, at: 100, item: 3, place, text: "right", certainty: "toConfirm", new: true },
    { kind: "placed", seq: 2, at: 900, item: 3, place, text: "right", certainty: "certain", new: false },
  ]).map((entry) => entry.line);
  assert.deepEqual(lines, ["“right” went to side, to confirm.", "“right” in side is confirmed now."]);
});
