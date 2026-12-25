// @fhr-den/symlab-shruti: the dictation state machine of Symlab Shruti, as WebAssembly.
// JSON in, JSON out; sound as Int16Array. The shapes are documented in docs/javascript.md of
// the repository and declared in index.d.ts.
//
// The WebAssembly module is loaded when this module is imported: from the file's bytes in
// Node (initSync), with fetch in a browser.

import init, { initSync, checkSettings as rawCheckSettings, RawDictation } from "./pkg/shruti_wasm.js";

const wasmUrl = new URL("./pkg/shruti_wasm_bg.wasm", import.meta.url);

if (typeof process === "object" && process.versions?.node && wasmUrl.protocol === "file:") {
  // A variable keeps bundlers for the browser from following this import.
  const fsModule = "node:fs";
  const { readFileSync } = await import(/* @vite-ignore */ fsModule);
  initSync({ module: readFileSync(wasmUrl) });
} else {
  await init({ module_or_path: wasmUrl });
}

/** The largest whole number a JavaScript number holds exactly. */
const INTEGER_MAX = Number.MAX_SAFE_INTEGER;

/** A non-negative safe integer as a BigInt, or a thrown Error naming `what`. */
function whole(value, what) {
  if (typeof value === "bigint") {
    if (value >= 0n && value <= BigInt(INTEGER_MAX)) return value;
  } else if (Number.isSafeInteger(value) && value >= 0) {
    return BigInt(value);
  }
  throw new Error(`${what}: expected a whole number from 0 to ${INTEGER_MAX}, got ${String(value)}`);
}

/** JSON text of a value given as an object or already as text. */
function jsonText(value, what) {
  if (typeof value === "string") return value;
  if (value === null || typeof value !== "object") {
    throw new Error(`${what}: expected an object or JSON text`);
  }
  return JSON.stringify(value);
}

/**
 * The problems of a settings draft; an empty array when it is valid.
 * Throws an Error when the value is not a settings draft at all (bad JSON, wrong types, an
 * unknown key).
 */
export function checkSettings(settings) {
  return JSON.parse(rawCheckSettings(jsonText(settings, "settings")));
}

/** One dictation. Make it with `Dictation.start`; call `free()` when done with it. */
export class Dictation {
  #raw;

  constructor(raw) {
    if (!(raw instanceof RawDictation)) {
      throw new Error("Dictation: use Dictation.start(settings, nowMs)");
    }
    this.#raw = raw;
  }

  /**
   * Starts a dictation. Returns `{ dictation, step }`. Settings with problems throw an Error
   * whose `problems` holds them, as `checkSettings` gives them.
   */
  static start(settings, nowMs) {
    const text = jsonText(settings, "settings");
    const at = whole(nowMs, "nowMs");
    const problems = JSON.parse(rawCheckSettings(text));
    if (problems.length > 0) {
      const messages = problems.map((problem) => problem.message).join("; ");
      const error = new Error(`settings: not valid: ${messages}`);
      error.problems = problems;
      throw error;
    }
    const raw = RawDictation.start(text, at);
    const step = JSON.parse(raw.takeFirstStep());
    return { dictation: new Dictation(raw), step };
  }

  /** Takes one command (an object or JSON text); returns the step it caused. */
  step(nowMs, command) {
    const at = whole(nowMs, "nowMs");
    return JSON.parse(this.#live().step(at, jsonText(command, "command")));
  }

  /** Takes a frame of sound without JSON; returns the step it caused. */
  sound(nowMs, part, partStart, offset, pcm) {
    if (!(pcm instanceof Int16Array)) {
      throw new Error("sound: pcm: expected an Int16Array");
    }
    if (!Number.isSafeInteger(part) || part < 0 || part > 0xffffffff) {
      throw new Error(`sound: part: expected a whole number from 0 to 4294967295, got ${part}`);
    }
    const position = new BigUint64Array([
      BigInt(part),
      whole(partStart, "partStart"),
      whole(offset, "offset"),
    ]);
    return JSON.parse(this.#live().sound(whole(nowMs, "nowMs"), position, pcm));
  }

  /** The sound of an awaited `hear` or `readLive` wish, or `undefined`. */
  wishSound(id) {
    if (id === null || typeof id !== "object") {
      throw new Error("wishSound: expected a wish id { epoch, number }");
    }
    const epoch = whole(id.epoch, "wishSound: epoch");
    if (epoch > 0xffffffffn) {
      throw new Error("wishSound: epoch: expected a whole number from 0 to 4294967295");
    }
    return this.#live().wishSound(Number(epoch), whole(id.number, "wishSound: number"));
  }

  /**
   * The problems an `addField` command would meet with this field, as `checkSettings` gives
   * them; an empty array when it would be added. Changes nothing. Throws an Error when the
   * value is not a field at all.
   */
  checkField(field) {
    return JSON.parse(this.#live().checkField(jsonText(field, "field")));
  }

  /** Items, open questions, the reading in spoken order, and the focus. */
  board() {
    return JSON.parse(this.#live().board());
  }

  /**
   * Answers a `place` wish by the rules of the `shruti-place` crate (spoken headings, the terms
   * of each field, the cursor), from this dictation's board and the fields' description. Returns
   * the `placed` answer, the same as the crate's for the same dictation; send it back in a
   * `result` command. A wrong wish or description throws an Error naming every fault.
   */
  placeByRules(wish, description) {
    const wishText = jsonText(wish, "wish");
    const descriptionText = jsonText(description, "description");
    return JSON.parse(this.#live().placeByRules(wishText, descriptionText));
  }

  /** What still stands between the dictation and its signature. Changes nothing. */
  readiness() {
    return JSON.parse(this.#live().readiness());
  }

  /** The events read as a history a person can follow. */
  history() {
    return JSON.parse(this.#live().history());
  }

  /** The events numbered after `afterSeq` (0 or nothing: all of them). */
  events(afterSeq = 0) {
    return JSON.parse(this.#live().events(whole(afterSeq, "afterSeq")));
  }

  /** Gives the dictation's memory back. The dictation cannot be used afterwards. */
  free() {
    if (this.#raw !== undefined) {
      this.#raw.free();
      this.#raw = undefined;
    }
  }

  #live() {
    if (this.#raw === undefined) {
      throw new Error("this dictation was freed");
    }
    return this.#raw;
  }
}
