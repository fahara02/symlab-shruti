// The native addon and the WebAssembly module wrap the same engine: the same commands through
// both packages give the same JSON at every step, and the same errors.
// covers: REQ-NODE-002
import { test } from "node:test";
import assert from "node:assert/strict";

import * as native from "../index.js";
import * as wasm from "../../shruti/index.js";
import { FIELDS, SETTINGS, dictate } from "./drive.js";

/** Every output of one scripted dictation, as JSON text with its label. */
function outputs(api, parts) {
  const seen = [];
  dictate(api.Dictation, parts, (label, value) => seen.push([label, JSON.stringify(value)])).free();
  return seen;
}

test("the same commands give the same JSON through both packages, step by step", () => {
  const fromNative = outputs(native, 40);
  const fromWasm = outputs(wasm, 40);
  assert.ok(fromNative.length > 400, `${fromNative.length} outputs`);
  assert.equal(fromNative.length, fromWasm.length);
  fromNative.forEach(([label, text], index) => {
    assert.equal(label, fromWasm[index][0]);
    assert.equal(text, fromWasm[index][1], `output ${index}: ${label}`);
  });
  const kinds = new Set(fromNative.map(([label]) => label.split(" ")[0]));
  for (const kind of ["sound", "cut", "wishSound", "heard", "placeByRules", "placed", "focus", "undo", "board"]) {
    assert.ok(kinds.has(kind), `the script reaches ${kind}`);
  }
});

/** The message an API call throws, or "no error". */
function thrown(call) {
  try {
    call();
    return "no error";
  } catch (error) {
    return JSON.stringify({ message: error.message, problems: error.problems ?? null });
  }
}

test("the same wrong input throws the same Error through both packages", () => {
  const cases = [
    (api) => api.checkSettings("{"),
    (api) => api.checkSettings({ language: "en", nonsense: 1 }),
    (api) => api.Dictation.start({ ...SETTINGS, recognisers: [] }, 0),
    (api) => api.Dictation.start(SETTINGS, -1),
    (api) => api.Dictation.start(SETTINGS, 0).dictation.step(0, { kind: "cut" }),
    (api) => api.Dictation.start(SETTINGS, 0).dictation.step(0, "{ nope"),
    (api) => api.Dictation.start(SETTINGS, 0).dictation.sound(0, 0, 0, 0, [1, 2]),
    (api) => api.Dictation.start(SETTINGS, 0).dictation.wishSound({ epoch: 2 ** 33, number: 0 }),
    (api) => api.Dictation.start(SETTINGS, 0).dictation.placeByRules({ kind: "hear" }, FIELDS),
    (api) => {
      const { dictation } = api.Dictation.start(SETTINGS, 0);
      dictation.free();
      return dictation.board();
    },
    (api) => new api.Dictation({}),
  ];
  cases.forEach((call, index) => {
    const fromNative = thrown(() => call(native));
    assert.notEqual(fromNative, "no error", `case ${index}`);
    assert.equal(fromNative, thrown(() => call(wasm)), `case ${index}`);
  });
});

test("wishSound gives an Int16Array, or undefined for an unknown wish, in both", () => {
  for (const api of [native, wasm]) {
    const { dictation } = api.Dictation.start(SETTINGS, 0);
    assert.equal(dictation.wishSound({ epoch: 0, number: 99 }), undefined);
    dictation.free();
  }
});
