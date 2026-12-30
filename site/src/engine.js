/**
 * The host of one card on this page: it gives the engine sound and commands, does the engine's wishes (hear a
 * part, read live words, place the words) and answers them, and sends a tick when the engine asks for one. The
 * engine itself is @fhr-den/symlab-shruti, Shruti's core as WebAssembly; everything it decides comes back as a step.
 */
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti";
import { propose } from "./placer.js";

export { checkSettings };
export { settingsFor } from "./settings.js";

/** The board as the placer reads it: words in spoken order, each marked when the person holds it. */
function placerBoard(board) {
  const persons = new Set();
  for (const item of board.items.filter((candidate) => candidate.owner === "person")) {
    for (const span of item.spans) {
      for (let word = span.words.start; word < span.words.end; word++) persons.add(`${JSON.stringify(span.source)}#${word}`);
    }
  }
  return {
    items: board.items,
    words: board.reading.map((word) => ({
      source: word.source,
      index: word.word,
      text: word.text,
      persons: persons.has(`${JSON.stringify(word.source)}#${word.word}`),
    })),
  };
}

const wishKey = (id) => `${id.epoch}:${id.number}`;

/** The answer to a hear or live wish: with word times when the hearing gave them. */
function answerOf(wish, heard) {
  const { text, times } = typeof heard === "string" ? { text: heard } : heard;
  if (wish.kind !== "hear") return { kind: "live", text };
  return times ? { kind: "heardTimed", text, times } : { kind: "heard", text };
}

export class Host {
  /**
   * @param {object} settings from `settingsFor`
   * @param {Map<number, string>} assigned the field each part starts in, chosen by the page as the part opens
   * @param {{hear(name, wish, pcm): Promise<string | {text: string, times?: object[]}>, live(wish, pcm): Promise<string>}} ears
   *   a hearing may give word times, `[{ startMs, endMs }]` one per word, from the start of the part
   * @param {(step: object, cause: string) => void} onStep every step, with what caused it
   */
  constructor(settings, assigned, ears, onStep) {
    this.settings = settings;
    this.assigned = assigned;
    this.ears = ears;
    this.onStep = onStep;
    this.origin = performance.now();
    this.forgotten = new Set();
    this.timer = undefined;
    const { dictation, step } = Dictation.start(settings, 0);
    this.dictation = dictation;
    this.finished = false;
    this.first = step;
  }

  /** Shows the first step, the one that holds the `started` event. */
  begin() {
    if (this.first) this.#take(this.first, "start");
    this.first = undefined;
  }

  now() {
    return Math.max(0, Math.round(performance.now() - this.origin));
  }

  /** One command; the step it causes is shown and its wishes are done. */
  command(command, cause = command.kind) {
    if (this.finished && command.kind !== "result") return undefined;
    const step = this.dictation.step(this.now(), command);
    this.#take(step, cause);
    return step;
  }

  /** A frame of sound, on the fast path. */
  sound(part, partStart, offset, pcm) {
    if (this.finished) return undefined;
    const step = this.dictation.sound(this.now(), part, partStart, offset, pcm);
    // Frames are many; a step is shown only when it says something.
    if (step.answer.kind !== "taken" || step.events.length || step.wishes.length || step.live.length || step.notes.length) {
      this.#take(step, "sound");
    }
    return step;
  }

  board() {
    return this.dictation.board();
  }

  /** What still stands between the dictation and a signature. */
  readiness() {
    return this.dictation.readiness();
  }

  /** The events read as a history a person can follow. */
  history() {
    return this.dictation.history();
  }

  #take(step, cause) {
    if (step.events.some((event) => event.kind === "finished")) this.finished = true;
    this.onStep(step, cause);
    for (const wish of step.wishes) this.#do(wish);
    this.#schedule(step.nextDeadline);
  }

  #schedule(deadline) {
    if (deadline === null || deadline === undefined) return;
    const wait = Math.max(0, deadline - this.now()) + 5;
    if (this.timer && this.timerAt <= deadline) return;
    clearTimeout(this.timer);
    this.timerAt = deadline;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      if (!this.finished) this.command({ kind: "tick" }, "tick");
    }, wait);
  }

  #answer(wish, answer) {
    if (this.forgotten.has(wishKey(wish.id))) return;
    this.command({ kind: "result", wish: wish.id, answer }, `answer to ${wish.kind}`);
  }

  #do(wish) {
    if (wish.kind === "forget") {
      this.forgotten.add(wishKey(wish.id));
      return;
    }
    if (wish.kind === "place") {
      // Placed on the next turn, so that a placement sees every word the same turn brought.
      setTimeout(() => this.#place(wish), 0);
      return;
    }
    const pcm = this.dictation.wishSound(wish.id);
    if (!pcm) return;
    const name = this.settings.recognisers[wish.recogniser ?? 0]?.name;
    const asked = wish.kind === "hear" ? this.ears.hear(name, wish, pcm) : this.ears.live(wish, pcm);
    asked.then(
      (heard) => this.#answer(wish, answerOf(wish, heard)),
      () => this.#answer(wish, { kind: "failed", why: "error" }),
    );
  }

  #place(wish) {
    if (this.finished || this.forgotten.has(wishKey(wish.id))) return;
    const board = this.dictation.board();
    const proposal = propose(placerBoard(board), this.assigned);
    this.#answer(wish, { kind: "placed", items: proposal.items });
  }

  free() {
    clearTimeout(this.timer);
    this.finished = true;
    this.dictation.free();
  }
}
