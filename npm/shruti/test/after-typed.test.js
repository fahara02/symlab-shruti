// The joining rule through the package: what goes between typed words and said words.
// covers: REQ-JOIN-009
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation } from "./subject.js";
import { settings } from "./settings.js";

function start() {
  const draft = settings();
  draft.languages.push({ code: "bn", scripts: ["bengali"] });
  return Dictation.start(draft, 0).dictation;
}

test("an incomplete typed denial and its said object are one sentence", () => {
  const dictation = start();
  const after = dictation.afterTyped("There is no", "broken glass in the hall.");
  assert.deepEqual(after, { join: "one", reason: "leftCannotEnd", between: " " });
  dictation.free();
});

test("a complete typed denial and a new said statement are two sentences", () => {
  const dictation = start();
  const after = dictation.afterTyped("No broken glass", "Small crack in the left window.");
  assert.equal(after.join, "two");
  assert.equal(after.between, ". ");
  dictation.free();
});

test("Bangla with the negation last: typed determiner, said its noun and verb, one sentence", () => {
  const dictation = start();
  const after = dictation.afterTyped("ঘরে কোনো", "শব্দ নেই।", "bn");
  assert.equal(after.join, "one");
  dictation.free();
});

test("a language the settings do not have is refused with an Error", () => {
  const dictation = start();
  assert.throws(() => dictation.afterTyped("a", "b", "xx"), /language/);
  assert.throws(() => dictation.afterTyped(1, "b"), /afterTyped/);
  dictation.free();
});
