// placeAgain and addField through the package: a new place wish when nothing new was heard, a
// field added without a new start, and the problems of a field the check refuses.
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation } from "./subject.js";
import { settings, tone } from "./settings.js";

/** A dictation that has heard one part and placed it; returns it with the item's id. */
function placed() {
  const { dictation } = Dictation.start(settings(), 0);
  const pcm = tone();
  dictation.sound(1000, 0, 0, 0, pcm);
  const cut = dictation.step(1000, { kind: "cut", part: 0, partStart: 0, length: pcm.length });
  const hear = cut.wishes.find((wish) => wish.kind === "hear");
  const heard = dictation.step(1300, {
    kind: "result",
    wish: hear.id,
    answer: { kind: "heard", text: "no water seen" },
  });
  const place = heard.wishes.find((wish) => wish.kind === "place");
  const source = dictation.board().reading[0].source;
  const answer = {
    kind: "placed",
    items: [{ place: { kind: "field", field: "notes" }, spans: [{ source, words: { start: 0, end: 3 } }] }],
  };
  const done = dictation.step(1600, { kind: "result", wish: place.id, answer });
  assert.deepEqual(done.answer, { kind: "taken" });
  assert.equal(done.wishes.length, 0);
  return dictation;
}

test("placeAgain gives a place wish when nothing new was heard", () => {
  const dictation = placed();
  const again = dictation.step(1700, { kind: "placeAgain" });
  assert.deepEqual(again.answer, { kind: "taken" });
  assert.deepEqual(again.events.map((event) => event.kind), ["placeAsked"]);
  assert.equal(again.wishes.filter((wish) => wish.kind === "place").length, 1);
  assert.equal(dictation.history().at(-1).kind, "placeAsked");
  dictation.free();
});

test("placeAgain with placement off is ignored with its reason", () => {
  const { dictation } = Dictation.start({ ...settings(), placement: false }, 0);
  const again = dictation.step(10, { kind: "placeAgain" });
  assert.deepEqual(again.answer, { kind: "ignored", why: "placementOff" });
  assert.equal(again.events.length, 0);
  dictation.free();
});

test("addField adds a field without a new start and asks for a placement", () => {
  const dictation = placed();
  const items = dictation.board().items;
  assert.deepEqual(dictation.checkField({ id: "extra" }), []);
  const added = dictation.step(1700, { kind: "addField", field: { id: "extra", words: ["bolt"] } });
  assert.deepEqual(added.answer, { kind: "taken" });
  assert.deepEqual(added.events[0].field, {
    id: "extra", fields: [], holdsAlone: false, words: ["bolt"], names: [],
  });
  assert.equal(added.wishes.filter((wish) => wish.kind === "place").length, 1);
  assert.deepEqual(dictation.board().items, items, "items keep their places");
  const focus = dictation.step(1800, { kind: "focus", field: "extra" });
  assert.deepEqual(focus.answer, { kind: "taken" });
  dictation.free();
});

test("a field the check refuses changes nothing and its problems are listed", () => {
  const dictation = placed();
  const problems = dictation.checkField({ id: "notes" });
  assert.equal(problems.length, 1);
  assert.equal(problems[0].kind, "duplicate");
  const refused = dictation.step(1700, { kind: "addField", field: { id: "notes" } });
  assert.deepEqual(refused.answer, { kind: "refused", why: { kind: "badField" } });
  assert.equal(refused.events.length, 0);
  assert.throws(() => dictation.checkField({ id: "x", colour: "red" }), /field/);
  assert.throws(() => dictation.step(1800, { kind: "addField" }), /command\.field/);
  dictation.free();
});
