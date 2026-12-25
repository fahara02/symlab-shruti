// The rule placer through the package: placeByRules answers a place wish the way the
// shruti-place crate does, the core takes the answer, and wrong input throws a named Error.
// The crate and the binding are compared byte for byte in crates/shruti-wasm/tests/rule_placer.rs.
// covers: REQ-PLACE-006
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation } from "./subject.js";
import { tone } from "./settings.js";

const SETTINGS = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"] }],
  recognisers: [{ name: "local" }],
  layout: {
    fields: [
      { id: "windows" },
      { id: "pumps" },
      { id: "panes", fields: [{ id: "pane" }, { id: "size" }] },
    ],
  },
  liveWords: false,
};

const FIELDS = {
  fields: [
    { id: "windows", title: "Windows", otherNames: ["the glass"], terms: ["window", "glass", "frame"] },
    { id: "pumps", title: "Pumps", terms: ["pump", "flow", "valve"] },
    { id: "pane", title: "Pane", terms: ["pane"] },
    { id: "size", title: "Size", terms: ["wide", "tall"] },
  ],
};

/** A dictation that says each text as a part of its own; returns it and the last place wish. */
function dictate(texts, focus) {
  const { dictation } = Dictation.start(SETTINGS, 0);
  let at = 0;
  if (focus) dictation.step(at, { kind: "focus", ...focus });
  let place;
  texts.forEach((text, part) => {
    at += 1000;
    const partStart = part * 100000;
    dictation.sound(at, part, partStart, 0, tone());
    const cut = dictation.step(at, { kind: "cut", part, partStart, length: 16000 });
    const hear = cut.wishes.find((wish) => wish.kind === "hear");
    const heard = dictation.step(at, { kind: "result", wish: hear.id, answer: { kind: "heard", text } });
    place = heard.wishes.find((wish) => wish.kind === "place") ?? place;
  });
  return { dictation, place, at };
}

/** Sends the rule answer back; the core must take it whole. Returns "field/row: text" per item. */
function placeAndRead(dictation, place, at, fields = FIELDS) {
  const answer = dictation.placeByRules(place, fields);
  const step = dictation.step(at + 100, { kind: "result", wish: place.id, answer });
  assert.deepEqual(step.answer, { kind: "taken" });
  assert.deepEqual(step.failures, []);
  const board = dictation.board();
  assert.deepEqual(board.leftOut, []);
  return board.items.map((item) => {
    const where = item.place.kind === "field" ? `${item.place.field}/${item.place.row}` : item.place.kind;
    return `${where}: ${item.text}`;
  });
}

test("spoken headings become instructions and lead the sentences after them", () => {
  const { dictation, place, at } = dictate(["Windows. two are cracked. Pumps: flow is low."]);
  assert.deepEqual(placeAndRead(dictation, place, at), [
    "instruction: Windows.",
    "windows/0: two are cracked.",
    "instruction: Pumps:",
    "pumps/0: flow is low.",
  ]);
  dictation.free();
});

test("terms, a tie, and words nothing points to", () => {
  const texts = ["the glass is clean.", "a valve and a frame.", "flow and valve near the window.", "nothing to add"];
  const { dictation, place, at } = dictate(texts);
  assert.deepEqual(placeAndRead(dictation, place, at), [
    "windows/0: the glass is clean. a valve and a frame.",
    "pumps/0: flow and valve near the window.",
    "notPlaced: nothing to add",
  ]);
  dictation.free();
});

test("a group's field takes the cursor's row; with no term the cursor's field is to confirm", () => {
  const { dictation, place, at } = dictate(["about one metre.", "the pane is fine."], { field: "size", row: 2 });
  const answer = dictation.placeByRules(place, FIELDS);
  assert.equal(answer.kind, "placed");
  assert.deepEqual(answer.forms, []);
  assert.deepEqual(
    answer.items.map((item) => [item.place, item.certainty, item.keep]),
    [
      [{ kind: "field", field: "size", row: 2 }, "toConfirm", null],
      [{ kind: "field", field: "pane", row: 2 }, "certain", null],
    ],
  );
  assert.deepEqual(placeAndRead(dictation, place, at), ["size/2: about one metre.", "pane/2: the pane is fine."]);
  dictation.free();
});

test("the same dictation and fields give the same answer, as objects or as JSON text", () => {
  const { dictation, place } = dictate(["Windows. two are cracked."]);
  const once = dictation.placeByRules(place, FIELDS);
  const again = dictation.placeByRules(JSON.stringify(place), JSON.stringify(FIELDS));
  assert.deepEqual(again, once);
  assert.deepEqual(dictation.placeByRules(place, { fields: [] }).items.map((item) => item.place.kind), ["notPlaced"]);
  dictation.free();
});

test("a wrong wish or description throws an Error naming every fault", () => {
  const { dictation, place } = dictate(["two panes are cracked."]);
  assert.throws(
    () => dictation.placeByRules({ kind: "forget", id: place.id }, FIELDS),
    { message: 'wish.kind: expected "place": a place wish' },
  );
  assert.throws(() => dictation.placeByRules(place, null), { message: "description: expected an object or JSON text" });
  assert.throws(
    () => dictation.placeByRules(place, { fields: [{ id: "windows", heading: "Windows" }] }),
    /^Error: description\.fields\[0\]: unknown key "heading"/,
  );
  const wrong = { fields: [{ id: "panes" }, { id: "windows" }, { id: "windows" }, { id: "doors" }] };
  assert.throws(() => dictation.placeByRules(place, wrong), {
    message:
      "description: not valid: fields[0]: not a field of the layout that takes words; " +
      "fields[2]: the field is described twice; fields[3]: not a field of the layout that takes words",
  });
  dictation.free();
  assert.throws(() => dictation.placeByRules(place, FIELDS), { message: "this dictation was freed" });
});

test("the README example, as written", () => {
  const settings = {
    language: "en",
    languages: [{ code: "en", scripts: ["latin"] }],
    recognisers: [{ name: "local" }],
    layout: { fields: [{ id: "windows" }, { id: "pumps" }] },
    liveWords: false,
  };
  const fields = {
    fields: [
      { id: "windows", title: "Windows", terms: ["glass", "frame"] },
      { id: "pumps", title: "Pumps", otherNames: ["the pumps"], terms: ["flow", "valve"] },
    ],
  };
  const { dictation } = Dictation.start(settings, 0);
  dictation.sound(1000, 0, 0, 0, new Int16Array(16000).fill(1));
  const cut = dictation.step(1000, { kind: "cut", part: 0, partStart: 0, length: 16000 });
  const hear = cut.wishes.find((wish) => wish.kind === "hear");
  const text = "Windows. two are cracked. Pumps: the flow is low.";
  const heard = dictation.step(1300, { kind: "result", wish: hear.id, answer: { kind: "heard", text } });
  const place = heard.wishes.find((wish) => wish.kind === "place");
  const answer = dictation.placeByRules(place, fields);
  dictation.step(1600, { kind: "result", wish: place.id, answer });
  assert.deepEqual(
    dictation.board().items.map((item) => `${item.place.field ?? item.place.kind}: ${item.text}`),
    ["instruction: Windows.", "windows: two are cracked.", "instruction: Pumps:", "pumps: the flow is low."],
  );
  dictation.free();
});
