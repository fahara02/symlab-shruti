// @fhr-den/symlab-shruti-node: the dictation state machine of Symlab Shruti as a native Node.js
// addon (napi-rs), for Node, Bun, Deno and Electron. The same API and types as the WebAssembly
// package @fhr-den/symlab-shruti, over the same Rust engine: switching is one import. JSON in,
// JSON out; sound as Int16Array. The shapes are documented in docs/javascript.md of the
// repository and declared in index.d.ts.
//
// dictation.js and index.d.ts are copies of npm/shruti's, made when the package is built or
// tested (scripts/copy-shared.js); binding.js finds the addon for this platform.

import { createApi } from "./dictation.js";
import { loadBinding } from "./binding.js";

export const { Dictation, checkSettings } = createApi(loadBinding());
export { BoardView } from "./dictation.js";
