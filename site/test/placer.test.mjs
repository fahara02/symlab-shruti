/**
 * The card's settings and its placer against the real engine, in Node, without a browser: the settings are valid,
 * and what a person says lands on the right line of the card, every word somewhere, none invented.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { Dictation, checkSettings } from "../../npm/shruti/index.js";
import { nextField, propose } from "../src/placer.js";
import { settingsFor } from "../src/settings.js";

test("the settings of every choice of recognisers are valid", () => {
  for (const recognisers of [["zipformer"], ["zipformer", "zipformer-beam"], ["zipformer", "moonshine"], ["typed"]]) {
    const settings = settingsFor({ recognisers, secondHearing: recognisers.length > 1, liveWords: true });
    assert.deepEqual(checkSettings(settings), [], `${recognisers}`);
  }
});

/**
 * Speaks each phrase as a part of quiet sound, as the page does: each part's field is chosen as it opens, the name
 * while the name is empty and no part is on its way to it, then the wish. With `together`, every part is cut before
 * any is heard, as when a person speaks faster than the model hears.
 */
function dictate(phrases, { together = false, chosen = [] } = {}) {
  const settings = settingsFor({ recognisers: ["first"], secondHearing: false, liveWords: false });
  const { dictation } = Dictation.start(settings, 0);
  const assigned = new Map();
  const pending = new Map();
  const hears = [];
  let now = 0;
  let start = 0;
  const steps = [];
  const answer = (step) => {
    for (const wish of step.wishes) {
      now += 10;
      if (wish.kind === "hear") {
        if (together) hears.push(wish);
        else hear(wish);
      } else if (wish.kind === "place") {
        const board = dictation.board();
        const words = board.reading.map((word) => ({ source: word.source, index: word.word, text: word.text, persons: false }));
        const proposal = propose({ items: board.items, words }, assigned);
        const placed = dictation.step(now, { kind: "result", wish: wish.id, answer: { kind: "placed", ...proposal } });
        steps.push(placed);
        answer(placed);
      }
    }
  };
  const hear = (wish) => {
    pending.delete(wish.part);
    answer(dictation.step(now, { kind: "result", wish: wish.id, answer: { kind: "heard", text: phrases[wish.part] } }));
  };
  phrases.forEach((text, part) => {
    const field = chosen[part] ?? nextField(dictation.board(), new Set(pending.values()));
    assigned.set(part, field);
    pending.set(part, field);
    const length = 16_000 * Math.max(1, text.split(" ").length);
    now += 100;
    dictation.sound(now, part, start, 0, new Int16Array(length).fill(30));
    answer(dictation.step(now, { kind: "cut", part, partStart: start, length }));
    start += length + 8_000;
  });
  for (const wish of hears) hear(wish);
  answer(dictation.step(now + 10, { kind: "stop", nextPart: phrases.length }));
  const board = dictation.board();
  dictation.free();
  const refused = steps.flatMap((step) => step.failures).filter((failure) => failure.kind === "placementRefused");
  assert.deepEqual(refused, [], "no placement was refused");
  return board;
}

const on = (board, field) =>
  board.items.filter((item) => item.place.kind === "field" && item.place.field === field).map((item) => item.text).join(" ");
const directions = (board) => board.items.filter((item) => item.place.kind === "instruction").map((item) => item.text);
const loose = (board) => board.items.filter((item) => item.place.kind === "notPlaced");

test("a name, a pause, then a wish: each on its line", () => {
  const board = dictate(["anna", "a quiet year with good friends"]);
  assert.equal(on(board, "name"), "anna");
  assert.equal(on(board, "wish"), "a quiet year with good friends");
  assert.deepEqual(loose(board), []);
});

test("“my name is” and “my wish is” steer, and are shown as directions, not written", () => {
  const board = dictate(["my name is anna", "my wish is a quiet year"]);
  assert.equal(on(board, "name"), "anna");
  assert.equal(on(board, "wish"), "a quiet year");
  assert.deepEqual(directions(board), ["my name is", "my wish is"]);
});

test("name and wish in one breath", () => {
  const board = dictate(["my name is anna and my wish is a quiet year with good friends"]);
  assert.equal(on(board, "name"), "anna");
  assert.equal(on(board, "wish"), "a quiet year with good friends");
  assert.deepEqual(directions(board), ["my name is", "and my wish is"]);
});

test("a greeting before the name is a direction; “I wish” moves to the wish and stays in it", () => {
  const board = dictate(["hi i'm tom", "i wish for long walks and good books"]);
  assert.equal(on(board, "name"), "tom");
  assert.equal(on(board, "wish"), "i wish for long walks and good books");
  assert.deepEqual(directions(board), ["hi i'm"]);
});

test("a wish said first goes to the wish, and the name waits for the next part", () => {
  const board = dictate(["i hope for a calm year with time for friends", "anna"]);
  assert.equal(on(board, "wish"), "i hope for a calm year with time for friends");
  assert.equal(on(board, "name"), "anna");
});

test("a long first part with no name in it is a wish, not a name", () => {
  const board = dictate(["more time outside and fewer late nights", "sam"]);
  assert.equal(on(board, "wish"), "more time outside and fewer late nights");
  assert.equal(on(board, "name"), "sam");
});

test("parts cut before any is heard still go name first, then wish", () => {
  const board = dictate(["anna", "a quiet year", "with good friends"], { together: true });
  assert.equal(on(board, "name"), "anna");
  assert.equal(on(board, "wish"), "a quiet year with good friends");
});

test("a tapped line takes the next part", () => {
  const board = dictate(["peace and quiet", "noor"], { chosen: ["wish", "name"] });
  assert.equal(on(board, "wish"), "peace and quiet");
  assert.equal(on(board, "name"), "noor");
});

test("a wish that starts with “no” stays whole: no correction takes it", () => {
  const board = dictate(["ana", "no more late nights"]);
  assert.equal(on(board, "name"), "ana");
  assert.equal(on(board, "wish"), "no more late nights");
});

test("every heard word is on the card or among the directions, once", () => {
  const phrases = ["hello my name is ravi", "and my wish is that everyone i love stays well", "and laughs a lot"];
  const board = dictate(phrases);
  const heard = phrases.join(" ").split(" ").sort();
  const shown = board.items.flatMap((item) => item.text.split(" ")).sort();
  assert.deepEqual(shown, heard);
});
