// Board changes through the package: after every step of a dictation with late answers, a part
// not heard, an undo, an edit and a placement refused twice, a BoardView kept from
// boardChanges alone is the same as board(). An event not reached yet answers readWhole.
// The same is checked natively in crates/shruti-wasm/tests/board_changes.rs and over the seeded
// runs in crates/shruti-core/tests/board_changes.rs.
// covers: REQ-PERF-002
import { test } from "node:test";
import assert from "node:assert/strict";

import { BoardView, Dictation } from "./subject.js";
import { tone } from "./settings.js";

const SETTINGS = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no"] }],
  recognisers: [{ name: "local" }],
  layout: { fields: [{ id: "windows" }, { id: "pumps" }, { id: "panes", fields: [{ id: "pane" }, { id: "size" }] }] },
  liveWords: false,
};

const FIELDS = {
  fields: [
    { id: "windows", title: "Windows", terms: ["window", "glass", "frame"] },
    { id: "pumps", title: "Pumps", terms: ["pump", "flow", "valve"] },
    { id: "pane", title: "Pane", terms: ["pane"] },
    { id: "size", title: "Size", terms: ["wide", "tall"] },
  ],
};

const PHRASES = [
  "the glass in the second window is cracked.",
  "Pumps. flow at the left pump is low today.",
  "a valve on the pump leaks a little.",
  "nothing else to add for this one now.",
];

test("a board kept from boardChanges is board() after every step", () => {
  const { dictation } = Dictation.start(SETTINGS, 0);
  const view = new BoardView();
  let at = 0;
  let part = 0;
  let place;
  let steps = 0;
  const run = (command) => {
    at += 100;
    const step = dictation.step(at, command);
    place = step.wishes.find((wish) => wish.kind === "place") ?? place;
    view.update(dictation);
    assert.deepEqual(view.board(), dictation.board(), `step ${steps}`);
    steps += 1;
    return step;
  };
  const cut = () => {
    const partStart = part * 100000;
    dictation.sound(at, part, partStart, 0, tone());
    const step = run({ kind: "cut", part, partStart, length: 16000 });
    part += 1;
    return step.wishes.find((wish) => wish.kind === "hear");
  };
  const hear = (wish, text) => run({ kind: "result", wish: wish.id, answer: { kind: "heard", text } });
  const placeByRules = () => {
    if (!place) return;
    const wish = place;
    place = undefined;
    run({ kind: "result", wish: wish.id, answer: dictation.placeByRules(wish, FIELDS) });
  };
  const placeWrongly = () => {
    const wish = place;
    place = undefined;
    const items = [{ place: { kind: "notPlaced" }, spans: [{ source: { kind: "part", part: 0 }, words: { start: 0, end: 999 } }] }];
    run({ kind: "result", wish: wish.id, answer: { kind: "placed", items } });
  };

  for (let index = 0; index < 30; index += 1) {
    hear(cut(), PHRASES[index % PHRASES.length]);
    placeByRules();
  }
  const first = cut();
  const second = cut();
  hear(second, "the pump is quiet now.");
  hear(first, "two panes are cracked.");
  placeByRules();
  const failing = cut();
  run({ kind: "result", wish: failing.id, answer: { kind: "failed", why: "error" } });
  run({ kind: "undo" });
  placeByRules();
  run({ kind: "edited", items: [dictation.board().items[0].id] });
  placeByRules();
  hear(cut(), "about two metres wide.");
  placeWrongly();
  placeWrongly();
  assert.ok(dictation.board().items.some((item) => item.place.kind === "notPlaced"));

  const whole = new BoardView();
  assert.equal(whole.apply(dictation.boardChanges(0)), true);
  assert.deepEqual(whole.board(), dictation.board());
  const last = dictation.events().length;
  assert.deepEqual(dictation.boardChanges(last + 1), { kind: "readWhole", seq: last });
  assert.equal(new BoardView().apply(dictation.boardChanges(last + 1)), false);
  assert.throws(() => dictation.boardChanges(-1), /sinceSeq/);
  dictation.free();
});
