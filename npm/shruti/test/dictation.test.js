// A whole dictation through the package: settings, frames, cut, the hear wish, the place wish,
// stop, finished. The native package runs these tests too (npm/shruti-node/scripts/test-shared.js).
// covers: REQ-NODE-001
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation } from "./subject.js";
import { settings, tone } from "./settings.js";

const FRAME = 1600;

/** Sends one part in frames on the fast path and cuts it; returns the cut's step. */
function speak(dictation, at, pcm) {
  for (let offset = 0; offset < pcm.length; offset += FRAME) {
    const frame = pcm.subarray(offset, offset + FRAME);
    const step = dictation.sound(at, 0, 0, offset, frame);
    assert.deepEqual(step.answer, { kind: "taken" });
  }
  return dictation.step(at, { kind: "cut", part: 0, partStart: 0, length: pcm.length });
}

test("a whole dictation: frames, cut, hear, place, stop, finished", () => {
  const { dictation, step: first } = Dictation.start(settings(), 0);
  assert.deepEqual(first.answer, { kind: "taken" });
  assert.equal(first.events[0].kind, "started");
  assert.equal(first.events[0].seq, 1);
  assert.equal(first.events[0].settings.recognisers[0].name, "local");

  const pcm = tone();
  const cut = speak(dictation, 1000, pcm);
  assert.deepEqual(cut.answer, { kind: "taken" });
  const hear = cut.wishes.find((wish) => wish.kind === "hear");
  assert.ok(hear, "a hear wish after the cut");
  assert.equal(hear.part, 0);
  assert.equal(hear.language, "en");
  assert.equal(hear.sampleRate, 16000);
  assert.equal(hear.samples, pcm.length);
  assert.equal(typeof cut.nextDeadline, "number");

  const sound = dictation.wishSound(hear.id);
  assert.ok(sound instanceof Int16Array);
  assert.deepEqual(sound, pcm);

  const heard = dictation.step(1300, {
    kind: "result",
    wish: hear.id,
    answer: { kind: "heard", text: "no water seen", confidence: 870 },
  });
  assert.deepEqual(heard.answer, { kind: "taken" });
  assert.equal(dictation.wishSound(hear.id), undefined, "sound goes once answered");
  const phrase = heard.events.find((event) => event.kind === "phrase");
  assert.equal(phrase.phrase.text, "no water seen");
  assert.equal(phrase.phrase.confidence, 870);
  const place = heard.wishes.find((wish) => wish.kind === "place");
  assert.ok(place, "a place wish after the phrase");
  assert.equal(place.refused, null);

  const board = dictation.board();
  assert.deepEqual(board.reading.map((word) => word.text), ["no", "water", "seen"]);
  assert.equal(board.leftOut.length, 1, "the unplaced phrase is left out");
  assert.equal(board.leftOut[0].text, "no water seen");
  assert.deepEqual(board.leftOut[0].place, { kind: "notPlaced" });
  const words = { start: board.reading[0].word, end: board.reading[2].word + 1 };
  const placed = dictation.step(1600, {
    kind: "result",
    wish: place.id,
    answer: {
      kind: "placed",
      items: [{
        place: { kind: "field", field: "notes", row: 0 },
        certainty: "certain",
        spans: [{ source: board.reading[0].source, words }],
      }],
    },
  });
  assert.deepEqual(placed.answer, { kind: "taken" });
  const placement = placed.events.find((event) => event.kind === "placed").placement;
  assert.equal(placement.changes[0].kind, "added");
  assert.equal(placement.changes[0].item.text, "no water seen");

  const after = dictation.board();
  assert.equal(after.items.length, 1);
  assert.deepEqual(after.items[0].place, { kind: "field", field: "notes", row: 0 });
  assert.equal(after.items[0].owner, "engine");
  assert.deepEqual(after.items[0].forms, []);
  assert.deepEqual(after.leftOut, []);

  const stopped = dictation.step(1700, { kind: "stop", nextPart: 1 });
  assert.deepEqual(stopped.answer, { kind: "taken" });
  const kinds = stopped.events.map((event) => event.kind);
  assert.ok(kinds.includes("stopping"), kinds.join());
  const finished = stopped.events.find((event) => event.kind === "finished");
  assert.ok(finished, kinds.join());
  assert.equal(finished.phrases, 1);

  const all = dictation.events();
  assert.deepEqual(all.map((event) => event.seq), all.map((_, index) => index + 1));
  assert.deepEqual(dictation.events(all.length - 1), all.slice(-1));

  const late = dictation.step(1800, { kind: "cut", part: 1, partStart: 16000, length: 10 });
  assert.deepEqual(late.answer, { kind: "refused", why: { kind: "finished" } });
  assert.deepEqual(late.events, []);
  dictation.free();
  assert.throws(() => dictation.board(), /freed/);
});

test("commands may come as JSON text, and the slow sound path matches the fast one", () => {
  const { dictation } = Dictation.start(JSON.stringify(settings()), 0);
  const frame = { kind: "sound", part: 0, partStart: 0, offset: 0, pcm: Array.from(tone(FRAME)) };
  const step = dictation.step(10, JSON.stringify(frame));
  assert.deepEqual(step.answer, { kind: "taken" });
  const again = dictation.sound(20, 0, 0, 0, tone(FRAME));
  assert.deepEqual(again.answer, { kind: "alreadyHad" });
  dictation.free();
});

test("bad JSON and bad numbers throw readable errors; the core's answers stay data", () => {
  const { dictation } = Dictation.start(settings(), 0);
  assert.throws(() => dictation.step(0, "{ not json"), /command: not valid JSON/);
  assert.throws(() => dictation.step(0, { kind: "jump" }), /command\.kind: unknown kind/);
  assert.throws(
    () => dictation.step(0, { kind: "cut", part: 0, partStart: 0 }),
    /command\.length: missing/,
  );
  assert.throws(() => dictation.step(0, { kind: "tick", when: 1 }), /unknown key "when"/);
  assert.throws(() => dictation.step(-1, { kind: "tick" }), /nowMs/);
  assert.throws(() => dictation.step(1.5, { kind: "tick" }), /nowMs/);
  assert.throws(() => dictation.sound(0, 0, 0, 0, [1, 2]), /Int16Array/);
  assert.throws(() => dictation.wishSound(null), /wish id/);

  const unknown = dictation.step(5, {
    kind: "result",
    wish: { epoch: 0, number: 99 },
    answer: { kind: "failed", why: "error" },
  });
  assert.deepEqual(unknown.answer, { kind: "ignored", why: "unknownWish" });
  const undo = dictation.step(6, { kind: "undo" });
  assert.deepEqual(undo.answer, { kind: "refused", why: { kind: "nothingToUndo" } });
  dictation.free();
  dictation.free();
});
