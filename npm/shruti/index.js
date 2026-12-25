// @fhr-den/symlab-shruti: the dictation state machine of Symlab Shruti, as WebAssembly.
// JSON in, JSON out; sound as Int16Array. The shapes are documented in docs/javascript.md of
// the repository and declared in index.d.ts.
//
// The WebAssembly module is loaded when this module is imported: from the file's bytes in
// Node (initSync), with fetch in a browser. The API itself is dictation.js, shared with the native
// package @fhr-den/symlab-shruti-node.

import init, { initSync, checkSettings as rawCheckSettings, RawDictation } from "./pkg/shruti_wasm.js";
import { createApi } from "./dictation.js";

const wasmUrl = new URL("./pkg/shruti_wasm_bg.wasm", import.meta.url);

if (typeof process === "object" && process.versions?.node && wasmUrl.protocol === "file:") {
  // A variable keeps bundlers for the browser from following this import.
  const fsModule = "node:fs";
  const { readFileSync } = await import(/* @vite-ignore */ fsModule);
  initSync({ module: readFileSync(wasmUrl) });
} else {
  await init({ module_or_path: wasmUrl });
}

export const { Dictation, checkSettings } = createApi({ RawDictation, checkSettings: rawCheckSettings });
export { BoardView } from "./dictation.js";
