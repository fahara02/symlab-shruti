// The JavaScript API of Symlab Shruti over a raw binding: `Dictation` and `checkSettings`.
// Shared by @fhr-den/symlab-shruti (the WebAssembly binding of crates/shruti-wasm) and
// @fhr-den/symlab-shruti-node (the native addon of crates/shruti-node), which copies this file
// when it is built. Both raw bindings have one shape: `checkSettings(text)` and a class
// `RawDictation` with `start(text, atMs)`, `takeFirstStep()`, the methods below and `free()`;
// whole numbers go in as BigInt, JSON as text, sound as Int16Array. Both wrap the same Rust
// engine (crates/shruti-engine-json), so both give the same JSON.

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

/** Reads an argument as a whole number. */
const moment = (what) => (value) => whole(value, what);
/** Reads an argument as a whole number, `fallback` when it is left out. */
const optionalMoment = (what, fallback) => (value) =>
  whole(value === undefined ? fallback : value, what);
/** Reads an argument as JSON text. */
const json = (what) => (value) => jsonText(value, what);

/**
 * The methods of a dictation that answer JSON, one row each: the raw method's name (the same in
 * both bindings) and how each argument is read, in order. A method the engine gains that answers
 * JSON is one row here, one line in each binding and one declaration in index.d.ts.
 */
const JSON_METHODS = {
  /** Takes one command (an object or JSON text); returns the step it caused. */
  step: [moment("nowMs"), json("command")],
  /** Items, open questions, the reading in spoken order, and the focus. */
  board: [],
  /**
   * Answers a `place` wish by the rules of the `shruti-place` crate (spoken headings, the terms
   * of each field, the cursor), from this dictation's board and the fields' description. Returns
   * the `placed` answer, the same as the crate's for the same dictation; send it back in a
   * `result` command. A wrong wish or description throws an Error naming every fault.
   */
  placeByRules: [json("wish"), json("description")],
  /**
   * What changed on the board after event `sinceSeq`: only the items and phrases that changed,
   * so a page that keeps the board pays for the change, not for the whole dictation. 0 gives the
   * whole board as changes. An event not reached yet gives `{ kind: "readWhole", seq }`: read
   * `board()` again. `BoardView` applies the changes.
   */
  boardChanges: [moment("sinceSeq")],
  /** What still stands between the dictation and its signature. Changes nothing. */
  readiness: [],
  /** The events read as a history a person can follow. */
  history: [],
  /** The events numbered after `afterSeq` (0 or nothing: all of them). */
  events: [optionalMoment("afterSeq", 0)],
};

/**
 * A board kept up to date from `boardChanges`: `view.update(dictation)` asks for the changes
 * since the last event it saw and applies them; `view.board()` is then the same as
 * `dictation.board()`. `apply(changes)` applies changes read some other way, and answers false
 * for `readWhole` (start a new view then).
 */
export class BoardView {
  #items = new Map();
  #reading = new Map();
  #questions = [];
  #leftOut = [];
  #focus = null;
  #spokenOrder = [];
  #changedReadings = [];
  #changesNotMade = [];
  /** The last event the view has seen; 0 before the first update. */
  seq = 0;

  /** Asks the dictation what changed since `seq` and applies it. */
  update(dictation) {
    if (!this.apply(dictation.boardChanges(this.seq))) {
      throw new Error("BoardView: the dictation answered readWhole; start a new view");
    }
    return this;
  }

  /** Applies changes; false for `readWhole`. */
  apply(changes) {
    if (changes.kind !== "changes") return false;
    for (const item of changes.items) this.#items.set(item.id, item);
    for (const id of changes.removed) this.#items.delete(id);
    for (const { part, words } of changes.reading) this.#reading.set(part, words);
    this.#questions = changes.questions;
    this.#leftOut = changes.leftOut;
    this.#focus = changes.focus;
    this.#spokenOrder = changes.spokenOrder ?? [];
    this.#changedReadings = changes.changedReadings ?? [];
    this.#changesNotMade = changes.changesNotMade ?? [];
    this.seq = changes.seq;
    return true;
  }

  /** The board in the shape of `dictation.board()`. */
  board() {
    const byNumber = (a, b) => a[0] - b[0];
    const items = [...this.#items.entries()].sort(byNumber).map(([, item]) => item);
    const parts = [...this.#reading.entries()].sort(byNumber);
    return {
      items,
      questions: this.#questions,
      reading: parts.flatMap(([, words]) => words),
      leftOut: this.#leftOut,
      focus: this.#focus,
      spokenOrder: this.#spokenOrder,
      changedReadings: this.#changedReadings,
      changesNotMade: this.#changesNotMade,
    };
  }
}

/**
 * The API over one raw binding: `{ Dictation, checkSettings }`.
 * @param {{ RawDictation: Function, checkSettings: (settings: string) => string }} binding
 */
export function createApi({ RawDictation, checkSettings: rawCheckSettings }) {
  /**
   * The problems of a settings draft; an empty array when it is valid.
   * Throws an Error when the value is not a settings draft at all (bad JSON, wrong types, an
   * unknown key).
   */
  function checkSettings(settings) {
    return JSON.parse(rawCheckSettings(jsonText(settings, "settings")));
  }

  /** One dictation. Make it with `Dictation.start`; call `free()` when done with it. */
  class Dictation {
    #raw;

    constructor(raw) {
      if (!(raw instanceof RawDictation)) {
        throw new Error("Dictation: use Dictation.start(settings, nowMs)");
      }
      this.#raw = raw;
    }

    static {
      for (const [name, readers] of Object.entries(JSON_METHODS)) {
        const method = {
          [name](...values) {
            const raw = this.#live();
            const args = readers.map((read, index) => read(values[index]));
            return JSON.parse(raw[name](...args));
          },
        }[name];
        Object.defineProperty(Dictation.prototype, name, {
          value: method,
          writable: true,
          configurable: true,
        });
      }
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
      const number = whole(id.number, "wishSound: number");
      return this.#live().wishSound(Number(epoch), number) ?? undefined;
    }

    /**
     * What goes between words a person typed and words said after them, by the joining rule of
     * the language `code` (the dictation's language when left out):
     * `{ join: "one" | "two" | "unsure", reason, between }`. Write `between` between them; when
     * it is `null`, put the said words in an item of their own (to confirm when unsure).
     */
    afterTyped(typed, said, code = "") {
      if (typeof typed !== "string" || typeof said !== "string" || typeof code !== "string") {
        throw new Error("afterTyped: expected text for typed, said and code");
      }
      return JSON.parse(this.#live().afterTyped(code, typed, said));
    }

    /**
     * The problems an `addField` command would meet with this field, as `checkSettings` gives
     * them; an empty array when it would be added. Changes nothing. Throws an Error when the
     * value is not a field at all.
     */
    checkField(field) {
      return JSON.parse(this.#live().checkField(jsonText(field, "field")));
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

  return { Dictation, checkSettings };
}
