// The speed of the native addon against the WebAssembly module, through the same API and the
// same scripted dictation (test/drive.js). For 10, 100 and 300 parts it times:
// - steps: every call of a dictation of that many parts (sound frames, cut, hear and place
//   answers, focus, undo, ticks), per call;
// - board: one `board()` call on a dictation that holds that many parts.
// Run it after building both packages: `npm run bench` (Node 22 or newer).
import { performance } from "node:perf_hooks";

import * as native from "../index.js";
import * as wasm from "../../shruti/index.js";
import { dictate } from "../test/drive.js";

const SIZES = (process.argv[2] ?? "10,100,300").split(",").map(Number);
const ROUNDS = 5;

/** The median of a list of numbers. */
function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
}

/** Microseconds per call over a whole dictation of `parts` parts, and the number of calls. */
function steps(api, parts) {
  let calls = 0;
  const started = performance.now();
  dictate(api.Dictation, parts, () => (calls += 1), { everyPart: false }).free();
  return { micros: ((performance.now() - started) * 1000) / calls, calls };
}

/** Microseconds per `board()` call on a dictation of `parts` parts. */
function board(api, parts) {
  const dictation = dictate(api.Dictation, parts, () => {}, { everyPart: false });
  const repeat = Math.max(20, Math.floor(3000 / parts));
  const started = performance.now();
  for (let index = 0; index < repeat; index += 1) dictation.board();
  const micros = ((performance.now() - started) * 1000) / repeat;
  dictation.free();
  return micros;
}

const apis = { native, wasm };
for (const api of Object.values(apis)) steps(api, 20); // warm up both
const rows = [];
for (const parts of SIZES) {
  const result = { parts };
  for (const [name, api] of Object.entries(apis)) {
    const runs = Array.from({ length: ROUNDS }, () => steps(api, parts));
    result[`${name}Step`] = median(runs.map((run) => run.micros));
    result.calls = runs[0].calls;
    result[`${name}Board`] = median(Array.from({ length: ROUNDS }, () => board(api, parts)));
  }
  rows.push(result);
}

const fixed = (value) => value.toFixed(1).padStart(9);
const times = (slow, fast) => `${(slow / fast).toFixed(2)}x`.padStart(7);
console.log(`node ${process.version}, ${process.platform}-${process.arch}; median of ${ROUNDS} runs, microseconds`);
console.log("parts  calls | step wasm  step native  faster | board wasm board native  faster");
for (const row of rows) {
  console.log(
    `${String(row.parts).padStart(5)} ${String(row.calls).padStart(6)} |` +
      `${fixed(row.wasmStep)}  ${fixed(row.nativeStep)}    ${times(row.wasmStep, row.nativeStep)} |` +
      `${fixed(row.wasmBoard)}  ${fixed(row.nativeBoard)}  ${times(row.wasmBoard, row.nativeBoard)}`,
  );
}
