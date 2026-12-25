// Cost per phrase as a dictation grows, through the package: 300 parts of about 8 heard words,
// every place wish answered by placeByRules. Prints the average of the 10 parts before 10, 100
// and 300 parts, in ms: the steps of a phrase, placeByRules, board(), and boardChanges(seq).
// Run after `npm run build`: node bench/length.js
import { Dictation } from "../index.js";

const SETTINGS = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no", "not"] }],
  recognisers: [{ name: "local" }],
  limits: { partsMax: 10000 },
  layout: { fields: [{ id: "windows" }, { id: "pumps" }, { id: "panes", fields: [{ id: "pane" }, { id: "size" }] }] },
  liveWords: false,
};
const FIELDS = {
  fields: [
    { id: "windows", title: "Windows", terms: ["window", "glass", "frame"] },
    { id: "pumps", title: "Pumps", terms: ["pump", "flow", "valve"] },
    { id: "pane", title: "Pane", terms: ["pane"] },
    { id: "size", title: "Size", terms: ["wide", "tall"] },
  ],
};
const PHRASES = [
  "the glass in the second window is cracked.",
  "flow at the left pump is low today.",
  "the frame near the door is bent badly.",
  "a valve on the pump leaks a little.",
  "the pane is about one metre wide.",
  "nothing else to add for this one now.",
];

const { dictation } = Dictation.start(SETTINGS, 0);
const pcm = new Int16Array(1600).map((_, index) => ((index * 31) % 2000) | 1);
const rows = [];
let at = 0;
let seq = 0;
const hasChanges = typeof dictation.boardChanges === "function";
for (let part = 0; part < 300; part += 1) {
  const row = { step: 0, place: 0, board: 0, changes: 0 };
  const partStart = part * 100000;
  let began = performance.now();
  for (let frame = 0; frame < 10; frame += 1) {
    at += 100;
    dictation.sound(at, part, partStart, frame * 1600, pcm);
  }
  const cut = dictation.step(at, { kind: "cut", part, partStart, length: 16000 });
  const hear = cut.wishes.find((wish) => wish.kind === "hear");
  at += 300;
  const heard = dictation.step(at, { kind: "result", wish: hear.id, answer: { kind: "heard", text: PHRASES[part % PHRASES.length] } });
  row.step += performance.now() - began;
  const place = heard.wishes.find((wish) => wish.kind === "place");
  began = performance.now();
  const answer = dictation.placeByRules(place, FIELDS);
  row.place = performance.now() - began;
  at += 50;
  began = performance.now();
  const placed = dictation.step(at, { kind: "result", wish: place.id, answer });
  row.step += performance.now() - began;
  if (placed.failures.length > 0) throw new Error(`refused at part ${part}`);
  began = performance.now();
  dictation.board();
  row.board = performance.now() - began;
  if (hasChanges) {
    began = performance.now();
    const changes = dictation.boardChanges(seq);
    row.changes = performance.now() - began;
    seq = changes.seq;
  }
  rows.push(row);
}
console.log("parts   steps  placeByRules  board()  boardChanges   (ms per phrase)");
for (const end of [10, 100, 300]) {
  const window = rows.slice(end - 10, end);
  const mean = (key) => (window.reduce((sum, row) => sum + row[key], 0) / window.length).toFixed(3);
  console.log(`${String(end).padStart(5)} ${mean("step").padStart(7)} ${mean("place").padStart(12)} ${mean("board").padStart(8)} ${mean("changes").padStart(12)}`);
}
dictation.free();
