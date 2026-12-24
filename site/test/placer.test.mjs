/**
 * The lab's settings and its rule placer against the real engine, in Node, without a browser: every layout's settings
 * are valid, and typed phrases land where the rules say, with numbers and units written by the engine's rules.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { Dictation, checkSettings } from "../../npm/shruti/index.js";
import { layouts } from "../src/layouts.js";
import { propose } from "../src/placer.js";
import { settingsFor } from "../src/settings.js";

const layout = (id) => layouts.find((candidate) => candidate.id === id);

test("the settings of every layout and every choice of recognisers are valid", () => {
  for (const each of layouts) {
    for (const recognisers of [["zipformer"], ["zipformer", "zipformer-beam"], ["zipformer", "moonshine"], ["first", "second"]]) {
      const settings = settingsFor({ layout: each, recognisers, secondHearing: recognisers.length > 1, liveWords: true });
      assert.deepEqual(checkSettings(settings), [], `${each.id} with ${recognisers}`);
    }
  }
});

/** Speaks each phrase as a part of quiet sound, hears it as typed, and answers every place wish with the placer. */
function dictate(layoutId, phrases) {
  const chosen = layout(layoutId);
  const settings = settingsFor({ layout: chosen, recognisers: ["first"], secondHearing: false, liveWords: false });
  const { dictation } = Dictation.start(settings, 0);
  let now = 0;
  let start = 0;
  const steps = [];
  const answer = (step) => {
    for (const wish of step.wishes) {
      now += 10;
      if (wish.kind === "hear") {
        const text = phrases[wish.part];
        answer(dictation.step(now, { kind: "result", wish: wish.id, answer: { kind: "heard", text } }));
      } else if (wish.kind === "place") {
        const board = dictation.board();
        const words = board.reading.map((word) => ({ source: word.source, index: word.word, text: word.text, persons: false }));
        const proposal = propose({ items: board.items, words }, board.focus, chosen);
        const placed = dictation.step(now, { kind: "result", wish: wish.id, answer: { kind: "placed", ...proposal } });
        steps.push(placed);
        answer(placed);
      }
    }
  };
  phrases.forEach((text, part) => {
    const length = 16_000 * Math.max(1, text.split(" ").length);
    now += 100;
    dictation.sound(now, part, start, 0, new Int16Array(length).fill(30));
    answer(dictation.step(now, { kind: "cut", part, partStart: start, length }));
    start += length + 8_000;
  });
  answer(dictation.step(now + 10, { kind: "stop", nextPart: phrases.length }));
  const board = dictation.board();
  dictation.free();
  return { board, steps };
}

const at = (board, field, row = 0) =>
  board.items.filter((item) => item.place.kind === "field" && item.place.field === field && item.place.row === row).map((item) => item.text);

test("an order: rows by item, numbers and units written by the engine's rules", () => {
  const { board, steps } = dictate("order", [
    "deliver to north yard",
    "item fire door quantity four size twenty five millimetres side left",
    "item hinge quantity twelve",
  ]);
  const refused = steps.flatMap((step) => step.failures).filter((failure) => failure.kind === "placementRefused");
  assert.deepEqual(refused, []);
  assert.deepEqual(at(board, "deliver-to"), ["north yard"]);
  assert.deepEqual(at(board, "item", 1), ["fire door"]);
  assert.deepEqual(at(board, "quantity", 1), ["4"]);
  assert.deepEqual(at(board, "size", 1), ["25 mm"]);
  assert.deepEqual(at(board, "hinge-side", 1), ["left"]);
  assert.deepEqual(at(board, "item", 2), ["hinge"]);
  assert.deepEqual(at(board, "quantity", 2), ["12"]);
  const instructions = board.items.filter((item) => item.place.kind === "instruction").map((item) => item.text);
  assert.ok(instructions.includes("item") && instructions.includes("quantity"), "spoken headings are instructions");
  const notPlaced = board.items.filter((item) => item.place.kind === "notPlaced").map((item) => item.text);
  assert.ok(!notPlaced.includes("item") && !notPlaced.includes("quantity"), "headings are not left unplaced");
});

test("an inspection: headings route, a negation stays with its word", () => {
  const { board } = dictate("inspection", ["location north stair", "side right", "defects no crack seen", "measurement twelve millimetres"]);
  assert.deepEqual(at(board, "location"), ["north stair"]);
  assert.deepEqual(at(board, "side"), ["right"]);
  assert.deepEqual(at(board, "defects"), ["no crack seen"]);
  assert.deepEqual(at(board, "measurement"), ["12 mm"]);
});

test("a meeting: words before any heading go by terms, or wait in not placed", () => {
  const { board } = dictate("meeting", ["we agreed to move the review", "the room was cold", "actions send the plan by friday"]);
  assert.deepEqual(at(board, "decisions"), ["we agreed to move the review"]);
  assert.deepEqual(at(board, "actions"), ["send the plan by friday"]);
  const notPlaced = board.items.filter((item) => item.place.kind === "notPlaced").map((item) => item.text).join(" ");
  assert.match(notPlaced, /the room was cold/);
});
