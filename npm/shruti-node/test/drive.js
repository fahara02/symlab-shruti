// One scripted dictation of many parts, driven through either package's API. The parity test
// compares what both packages give at every step; the speed comparison times the same script.

export const SETTINGS = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no"] }],
  recognisers: [{ name: "local" }],
  layout: {
    fields: [
      { id: "windows" },
      { id: "pumps" },
      { id: "panes", fields: [{ id: "pane" }, { id: "size" }] },
    ],
  },
  liveWords: false,
};

export const FIELDS = {
  fields: [
    { id: "windows", title: "Windows", otherNames: ["the glass"], terms: ["window", "glass", "frame"] },
    { id: "pumps", title: "Pumps", terms: ["pump", "flow", "valve"] },
    { id: "pane", title: "Pane", terms: ["pane"] },
    { id: "size", title: "Size", terms: ["wide", "tall"] },
  ],
};

const TEXTS = [
  "Windows. two are cracked.",
  "Pumps: flow is low.",
  "the glass is clean.",
  "a valve and a frame.",
  "pane three is 40 wide.",
  "scratch that",
  "flow and valve near the window.",
  "nothing to add",
];

/** Samples per part: a tenth of a second at 16 kHz, in frames of 400. */
export const PART_SAMPLES = 1600;
const FRAME = 400;

/** A tone that is never all silence; `seed` makes each part's samples its own. */
export function tone(length, seed) {
  const pcm = new Int16Array(length);
  for (let index = 0; index < length; index += 1) {
    pcm[index] = ((index * 31 + seed * 17) % 2000) | 1;
  }
  return pcm;
}

/**
 * Says `parts` parts through `Dictation` of one package: frames, a cut, the hear answer, the
 * rule placer's answer, with a focus, an undo and ticks along the way. `seen(label, value)` is
 * called with every output in order; `board` and the event list are read after each part when
 * `everyPart` is set.
 */
export function dictate(Dictation, parts, seen = () => {}, { everyPart = true } = {}) {
  const { dictation, step } = Dictation.start(SETTINGS, 0);
  seen("start", step);
  let at = 0;
  for (let part = 0; part < parts; part += 1) {
    at += 1000;
    const partStart = part * 100000;
    const pcm = tone(PART_SAMPLES, part);
    for (let offset = 0; offset < pcm.length; offset += FRAME) {
      seen(`sound ${part}/${offset}`, dictation.sound(at, part, partStart, offset, pcm.subarray(offset, offset + FRAME)));
    }
    const cut = dictation.step(at, { kind: "cut", part, partStart, length: pcm.length });
    seen(`cut ${part}`, cut);
    const hear = cut.wishes.find((wish) => wish.kind === "hear");
    if (hear) {
      seen(`wishSound ${part}`, Array.from(dictation.wishSound(hear.id) ?? []));
      const text = TEXTS[part % TEXTS.length];
      const heard = dictation.step(at + 100, { kind: "result", wish: hear.id, answer: { kind: "heard", text } });
      seen(`heard ${part}`, heard);
      for (const place of heard.wishes.filter((wish) => wish.kind === "place")) {
        const answer = dictation.placeByRules(place, FIELDS);
        seen(`placeByRules ${part}`, answer);
        seen(`placed ${part}`, dictation.step(at + 200, { kind: "result", wish: place.id, answer }));
      }
    }
    if (part % 7 === 3) seen(`focus ${part}`, dictation.step(at + 300, { kind: "focus", field: "pumps" }));
    if (part % 11 === 5) seen(`undo ${part}`, dictation.step(at + 400, { kind: "undo" }));
    seen(`tick ${part}`, dictation.step(at + 500, { kind: "tick" }));
    if (everyPart) {
      seen(`board ${part}`, dictation.board());
      seen(`events ${part}`, dictation.events(Math.max(0, part * 3)));
    }
  }
  seen("readiness", dictation.readiness());
  seen("history", dictation.history());
  seen("stop", dictation.step(at + 1000, { kind: "stop", nextPart: parts }));
  seen("board", dictation.board());
  seen("events", dictation.events());
  return dictation;
}
