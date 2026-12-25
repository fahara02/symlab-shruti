// The same commands at the same moments give the same JSON, step by step.
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation } from "./subject.js";
import { settings, tone } from "./settings.js";

/** Runs one dictation and returns the JSON text of every step, board and event list. */
function run() {
  const seen = [];
  const { dictation, step } = Dictation.start(settings(), 0);
  seen.push(JSON.stringify(step));
  const pcm = tone(8000, 7);
  seen.push(JSON.stringify(dictation.sound(100, 0, 0, 0, pcm)));
  const cut = dictation.step(200, { kind: "cut", part: 0, partStart: 0, length: 8000 });
  seen.push(JSON.stringify(cut));
  const hear = cut.wishes.find((wish) => wish.kind === "hear");
  const heard = dictation.step(300, {
    kind: "result",
    wish: hear.id,
    answer: { kind: "heard", text: "left side clear", confidence: null },
  });
  seen.push(JSON.stringify(heard));
  seen.push(JSON.stringify(dictation.step(400, { kind: "focus", field: "notes" })));
  seen.push(JSON.stringify(dictation.step(99999, { kind: "tick" })));
  seen.push(JSON.stringify(dictation.board()));
  seen.push(JSON.stringify(dictation.events()));
  dictation.free();
  return seen;
}

test("a step is deterministic: same inputs, same JSON", () => {
  const first = run();
  const second = run();
  assert.equal(first.length, second.length);
  first.forEach((text, index) => assert.equal(second[index], text, `output ${index}`));
});
