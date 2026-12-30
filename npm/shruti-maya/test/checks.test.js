import { test } from "node:test";
import assert from "node:assert/strict";
import { accounting, ledger, truthful, boundedStop, noUnhandled, TAIL_MAX } from "../src/checks.js";

/** A tab as Maya keeps one: its handles' messages and states, its captures. */
function tab(messages, { states = [], captures = [], alive = true } = {}) {
  return { label: "A", alive, captures, handles: [{ messages: messages.map((m) => ({ at: 0, ...m })), states, stops: [] }] };
}
const phrase = (dictationId, seq, part, length, extra = {}) => ({ dictationId, message: { kind: "event", event: { seq, kind: "phrase", phrase: { part, start: 0, length, text: "x", ...extra } } } });
const cut = (dictationId, part, length, extra = {}) => ({ kind: "command", dictationId, command: { kind: "cut", part, partStart: 0, length, ...extra }, answer: { kind: "taken" } });

// covers: REQ-MAYA-005
test("sample accounting finds loss, a missing part, a short part and the same sound twice", () => {
  const captures = [{ captured: 30_000 }];
  // Every sample heard once: ok.
  const good = ledger([tab([phrase("d1", 1, 0, 16_000), phrase("d1", 2, 1, 12_000)])], [cut("d1", 0, 16_000), cut("d1", 1, 12_000)]);
  const [loss, whole, dups] = accounting({ ledger: good, taken: 28_000, captures });
  assert.equal(loss.ok, true, loss.detail);
  assert.equal(whole.ok, true);
  assert.equal(dups.ok, true);
  // A part the hub never ended: loss.
  const lost = accounting({ ledger: good, taken: 32_000, captures: [{ captured: 33_000 }] })[0];
  assert.equal(lost.ok, false);
  assert.match(lost.detail, /lost 4000 samples/);
  // A missing event is loss even when the counts agree.
  const missing = ledger([tab([phrase("d1", 1, 0, 16_000), { dictationId: "d1", message: { kind: "event", event: { seq: 2, kind: "missing", missing: { part: 1, last: 1 } } } }])], []);
  assert.equal(accounting({ ledger: missing, taken: 16_000, captures: [{ captured: 16_000 }] })[0].ok, false);
  // Captured far beyond taken (sound the worker never took): loss.
  assert.equal(accounting({ ledger: good, taken: 28_000, captures: [{ captured: 28_000 + TAIL_MAX + 1 }] })[0].ok, false);
  // A phrase shorter than its cut.
  const short = ledger([tab([phrase("d1", 1, 0, 15_000)])], [cut("d1", 0, 16_000)]);
  assert.equal(accounting({ ledger: short, taken: 15_000, captures: [{ captured: 15_000 }] })[1].ok, false);
  // The same soundSha256 committed twice (a re-home that heard a part again and kept both).
  const twice = ledger([tab([phrase("d1", 1, 0, 16_000, { soundSha256: "ab" }), phrase("d2", 1, 0, 16_000, { soundSha256: "ab", rehomedFrom: { dictationId: "d0", part: 7 } })])], []);
  assert.equal(accounting({ ledger: twice, taken: 32_000, captures: [{ captured: 32_000 }] })[2].ok, false);
  // Two parts of one dictation with the same samples (digital silence) are not a duplicate.
  const silence = ledger([tab([phrase("d1", 1, 0, 16_000, { soundSha256: "00" }), phrase("d1", 2, 1, 16_000, { soundSha256: "00" })])], []);
  assert.equal(accounting({ ledger: silence, taken: 32_000, captures: [{ captured: 32_000 }] })[2].ok, true);
  // A moved part heard in the new dictation counts once, at its first place.
  const moved = ledger([tab([phrase("d2", 1, 0, 16_000, { rehomedFrom: { dictationId: "d1", part: 3 } })])], []);
  assert.equal(accounting({ ledger: moved, taken: 16_000, captures: [{ captured: 16_000 }] })[0].ok, true);
  // The same event delivered to two tabs (or twice after a resume) counts once.
  const both = ledger([tab([phrase("d1", 1, 0, 16_000)]), tab([phrase("d1", 1, 0, 16_000)])], []);
  assert.equal(accounting({ ledger: both, taken: 16_000, captures: [{ captured: 16_000 }] })[0].ok, true);
  // A voiceless part the hub took counts as heard.
  const quiet = ledger([tab([])], [cut("d1", 0, 8_000, { voiced: false })]);
  assert.equal(accounting({ ledger: quiet, taken: 8_000, captures: [{ captured: 8_000 }] })[0].ok, true);
});

// covers: REQ-MAYA-005
test("truthful state, unhandled errors and the bounded stop are judged, and an unmade check is skipped", () => {
  const lie = tab([], { states: [{ at: 1, state: { kind: "micFailed", code: "DEVICE_LOST" } }] });
  assert.equal(truthful([lie]).ok, false);
  assert.equal(truthful([lie], { micErrors: 1 }).ok, true);
  const speaking = tab([], { states: [{ at: 1, state: { kind: "speaking" } }], captures: [{ live: false }] });
  assert.equal(truthful([speaking]).ok, false);
  assert.equal(truthful([{ ...speaking, alive: false }]).ok, true, "a closed page is not judged");
  assert.equal(noUnhandled([]).ok, true);
  assert.equal(noUnhandled([new Error("x")]).ok, false);
  assert.equal(noUnhandled([], 1).ok, false);
  assert.equal(boundedStop([{ what: "stop", ms: 30 }]).ok, true);
  assert.equal(boundedStop([{ what: "stop", ms: 201 }]).ok, false);
  assert.equal(boundedStop([{ what: "stop", ms: null }]).ok, false, "never stopped");
  const none = boundedStop([]);
  assert.equal(none.ok, null, "skipped, never ok");
  assert.match(none.skipped, /no stop/);
});

// covers: REQ-ISON-007
test("with reported gaps the accounting allows exactly those missing parts and no other", () => {
  const gap = { dictationId: "d1", message: { kind: "event", event: { seq: 2, kind: "missing", missing: { part: 1, last: 1, from: 16_000, to: 16_043 } } } };
  const l = ledger([tab([phrase("d1", 1, 0, 16_000), gap, phrase("d1", 3, 2, 12_000)])], [cut("d1", 0, 16_000), cut("d1", 2, 12_000)]);
  const losses = [{ dictationId: "d1", part: 1, from: 16_000, to: 16_043 }];
  const exact = accounting({ ledger: l, taken: 28_000, captures: [{ captured: 28_000 }], losses })[0];
  assert.equal(exact.ok, true, exact.detail);
  assert.match(exact.detail, /reported lost 43 in 1 gap/);
  // The same missing part without a reported gap is loss, as always.
  assert.equal(accounting({ ledger: l, taken: 28_000, captures: [{ captured: 28_000 }] })[0].ok, false);
  // A gap never reported missing (a silent splice) is red.
  const spliced = ledger([tab([phrase("d1", 1, 0, 16_000), phrase("d1", 2, 1, 12_000)])], []);
  const silent = accounting({ ledger: spliced, taken: 28_000, captures: [{ captured: 28_000 }], losses })[0];
  assert.equal(silent.ok, false);
  assert.match(silent.detail, /never reported missing/);
  // Reported somewhere else (another range) is red too.
  const elsewhere = accounting({ ledger: l, taken: 28_000, captures: [{ captured: 28_000 }], losses: [{ ...losses[0], to: 16_100 }] })[0];
  assert.equal(elsewhere.ok, false);
  // Padding: samples heard that the capture never gave are extra.
  const padded = accounting({ ledger: l, taken: 28_043, captures: [{ captured: 28_000 }], losses })[0];
  assert.equal(padded.ok, false);
});
