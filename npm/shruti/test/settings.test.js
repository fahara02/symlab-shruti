// checkSettings: problems as data, bad JSON as thrown errors.
import { test } from "node:test";
import assert from "node:assert/strict";

import { Dictation, checkSettings } from "./subject.js";
import { settings } from "./settings.js";

test("valid settings have no problems", () => {
  assert.deepEqual(checkSettings(settings()), []);
  assert.deepEqual(checkSettings(JSON.stringify(settings())), []);
});

test("every problem is reported at once, each with a message", () => {
  const draft = {
    ...settings(),
    sampleRateHz: 5,
    recognisers: [],
    language: "fr",
    layout: { fields: [{ id: "notes" }, { id: "notes" }] },
    limits: { partMsMax: 1 },
  };
  const problems = checkSettings(draft);
  const kinds = problems.map((problem) => problem.kind);
  assert.ok(kinds.includes("outOfRange"), kinds.join());
  assert.ok(kinds.includes("missing"), kinds.join());
  assert.ok(kinds.includes("unknown"), kinds.join());
  assert.ok(kinds.includes("duplicate"), kinds.join());
  for (const problem of problems) {
    assert.equal(typeof problem.message, "string");
    assert.ok(problem.message.length > 0);
  }
  const rate = problems.find((problem) => problem.name === "sample_rate_hz");
  assert.equal(rate.value, 5);
  assert.deepEqual(problems.find((p) => p.kind === "missing").what, "a recogniser");
});

test("groups of fields are read", () => {
  const draft = settings();
  draft.layout.fields.push({
    id: "rows",
    fields: [{ id: "name" }, { id: "amount", holdsAlone: true }],
  });
  assert.deepEqual(checkSettings(draft), []);
  draft.layout.fields[1].fields[0].fields = [{ id: "deeper" }];
  assert.equal(checkSettings(draft)[0].kind, "tooDeep");
});

test("a draft that is not a draft throws", () => {
  assert.throws(() => checkSettings("{"), /settings: not valid JSON/);
  assert.throws(() => checkSettings(42), /expected an object or JSON text/);
  assert.throws(() => checkSettings({ ...settings(), langauge: "en" }), /unknown key "langauge"/);
  const wrongScript = settings();
  wrongScript.languages[0].scripts = ["klingon"];
  assert.throws(() => checkSettings(wrongScript), /settings\.languages\[0\]\.scripts\[0\]/);
  assert.throws(() => checkSettings({ ...settings(), liveWords: "yes" }), /liveWords/);
});

test("starting with problems throws an error that holds them", () => {
  const draft = { ...settings(), recognisers: [] };
  assert.throws(
    () => Dictation.start(draft, 0),
    (error) => error instanceof Error
      && /settings: not valid: missing: a recogniser/.test(error.message)
      && error.problems[0].kind === "missing",
  );
});
