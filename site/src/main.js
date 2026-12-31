/**
 * Say your New Year wish: a person speaks, Ison captures 16 kHz frames, a local model hears each part, and Shruti's
 * engine commits the phrases in order and checks where the words are placed on the card. This file wires the page.
 */
import { Host, settingsFor } from "./engine.js";
import { Hearing, RECOGNISERS, bytesFor } from "./hearing/hearing.js";
import { forgetPinned } from "./hearing/fetch-pinned.js";
import { wordTimes } from "./hearing/word-times.js";
import { nextField } from "./placer.js";
import { samples } from "./samples.js";
import { Segmenter } from "./sound/segmenter.js";
import { Tape, play } from "./sound/tape.js";
import {
  explain,
  microphonePermission,
  microphoneReachable,
  openMicrophone,
  prepare,
  sampleTrack,
  startCapture,
} from "./sound/capture.js";
import { typedEars, typedSound } from "./typed.js";
import * as card from "./ui/card.js";
import { drawKeepsake, keep } from "./ui/keepsake.js";
import * as record from "./ui/record.js";
import { showHistory, showReadiness } from "./ui/sign.js";

const byId = (id) => document.getElementById(id);
const say = (text) => (byId("status").textContent = text);
const megabytes = (bytes) => `${(bytes / 1_000_000).toFixed(1)} MB`;
const chosenSecond = () => document.querySelector('input[name="second"]:checked').value;
const year = card.cardYear();
const FIELD_WORDS = { name: "your name", wish: "your wish" };

/** Everything about the card on the table. */
const desk = {
  host: undefined,
  /** "voice", "sample" or "typed". */
  mode: "voice",
  capture: undefined,
  input: undefined,
  segmenter: undefined,
  /** True once the model is ready and the engine listens: frames before it only teach the room's level. */
  ready: false,
  stopping: false,
  /** The field each part started in, chosen as it opened; the placer reads it. */
  assigned: new Map(),
  /** Parts cut but not yet committed, with their field. */
  pending: new Map(),
  /** The line the person tapped: the next part goes there. */
  chosen: undefined,
  openField: undefined,
  /** Why the engine doubts a part's words, by part. */
  doubts: new Map(),
  personText: new Map(),
  typed: new Map(),
  nextTypedPart: 0,
  /** Where this capture's sample offsets start on the dictation's clock. */
  base: 0,
  /** The page's own copy of the sound, for "hear it again"; never sent anywhere. */
  tape: new Tape(),
  heardFrom: Infinity,
  heardTo: 0,
  times: new Map(),
  text: { name: "", wish: "" },
  quietTimer: undefined,
  /** What the capture reported going wrong, and how many frames it gave: for the curious and the tests. */
  troubles: [],
  frames: 0,
};

// ---- The model ----------------------------------------------------------------------------------------------------

const hearing = new Hearing(new URL("./hearing-worker.js", import.meta.url), onModelProgress);
const progress = new Map();
let loading = [];

/** Progress of every file of the models being loaded, as one bar. */
function onModelProgress(model, file, loaded) {
  progress.set(`${model}:${file}`, loaded);
  const total = loading.reduce((sum, name) => sum + bytesFor(name), 0);
  let sum = 0;
  for (const [key, value] of progress) if (loading.some((name) => key.startsWith(`${name}:`))) sum += value;
  const share = Math.min(1, sum / Math.max(1, total));
  byId("progress-fill").style.width = `${(share * 100).toFixed(1)}%`;
  byId("progress-text").textContent = `Getting the ear ready: ${megabytes(sum)} of ${megabytes(total)}`;
  markModel(model, "loading", `${megabytes(sum)} of ${megabytes(total)}, checked as it lands`);
}

function markModel(model, state, text) {
  const row = document.querySelector(`.model[data-model="${model}"]`);
  if (!row) return;
  row.dataset.state = state;
  row.querySelector(".model-state").textContent = text;
}

async function loadModels(names) {
  loading = [...new Set(names.map((name) => RECOGNISERS[name].model))];
  const wanted = loading.filter((model) => !hearing.isReady(Object.keys(RECOGNISERS).find((name) => RECOGNISERS[name].model === model)));
  if (wanted.length === 0) return;
  byId("progress").hidden = false;
  byId("progress-fill").style.width = "0%";
  byId("progress-text").textContent = "Getting the ear ready";
  try {
    await Promise.all(
      wanted.map(async (model) => {
        await hearing.load(model);
        markModel(model, "ready", "ready, checked by SHA-256, kept in this browser");
      }),
    );
  } catch (error) {
    for (const model of wanted) if (!hearing.isReady(model)) markModel(model, "failed", "could not load");
    throw error;
  } finally {
    byId("progress").hidden = true;
  }
}

// ---- The engine's side --------------------------------------------------------------------------------------------

function recogniserName(index) {
  const name = desk.host?.settings.recognisers[index]?.name;
  if (name === "typed") return "what you typed";
  return name ? (RECOGNISERS[name]?.title ?? `${name} hearing`) : `recogniser ${index}`;
}

/** The model's ears: the first recogniser also reads the live words. */
const modelEars = {
  async hear(name, wish, pcm) {
    const heard = await hearing.hear(name, pcm, wish.sampleRate);
    // Zipformer writes in capitals; the case is the only thing changed, never a word.
    const text = name.startsWith("zipformer") ? heard.text.toLowerCase() : heard.text;
    const clipMs = Math.floor((pcm.length * 1000) / wish.sampleRate);
    return { text, times: wordTimes(text, heard.tokens, heard.timestamps, clipMs) };
  },
  async live(wish, pcm) {
    const name = desk.host.settings.recognisers[0].name;
    const { text } = await hearing.hear(name, pcm, wish.sampleRate);
    return name.startsWith("zipformer") ? text.toLowerCase() : text;
  },
};

function onStep(step, host) {
  if (host !== desk.host) return; // A step of a card already put away.
  const now = host.now();
  record.logStep(step, now, recogniserName);
  for (const live of step.live) {
    record.showLive(live);
    card.showGhost(desk.assigned.get(live.part), `${live.settled} ${live.moving}`.trim());
  }
  for (const note of step.notes) if (note.kind === "cutByEngine") desk.segmenter?.cutByEngine(note.part);
  for (const failure of step.failures) if (failure.kind === "answerRefused") record.addRefusal(failure, recogniserName);
  for (const event of step.events) onEvent(event);
  if (step.events.length > 0) redraw();
}

const DOUBTS = [
  ["disputed", "disputed"],
  ["lowConfidence", "lowConfidence"],
  ["provisional", "provisional"],
];

function onEvent(event) {
  if (["phrase", "notHeard", "discarded", "missing"].includes(event.kind)) {
    record.addSlip(event, recogniserName, (part) => desk.host?.command({ kind: "undo", part }));
    const part = event.phrase?.part ?? event.notHeard?.part ?? event.part ?? event.missing?.part;
    desk.pending.delete(part);
    if (event.kind === "phrase") {
      const { phrase } = event;
      record.cutTape(phrase.text);
      card.showGhost(null, "");
      const doubt = DOUBTS.find(([key]) => phrase.doubt[key])?.[1] ?? (phrase.fromUnvoiced ? "unvoiced" : undefined);
      if (doubt) desk.doubts.set(phrase.part, doubt);
      if (phrase.times.length > 0) desk.times.set(phrase.part, phrase.times);
    }
  }
  if (event.kind === "undone") record.strikeSlip(event.part);
  if (event.kind === "finished") onFinished();
}

/** Why the engine is unsure of an item, if it is. */
function doubtOf(item) {
  if (item.owner === "person") return undefined;
  if (item.disputes.length > 0) return "disputed";
  if (item.certainty === "toConfirm") return "toConfirm";
  for (const span of item.spans) {
    if (span.source.kind === "part" && desk.doubts.has(span.source.part)) return desk.doubts.get(span.source.part);
  }
  return undefined;
}

function redraw() {
  if (!desk.host) return;
  const board = desk.host.board();
  desk.text = card.pasteItems(inSpokenOrder(board), { doubts: doubtOf, personText: desk.personText });
  // A finished card takes no more answers: an open question's words stay marked as unsure on the card.
  const open = desk.host.finished ? [] : board.questions;
  record.showQuestions(open, (question, reply) => desk.host.command({ kind: "answer", question, reply }));
  byId("questions-count").textContent = String(board.questions.length);
  showReadiness(desk.host.readiness());
  if (byId("history-box").open) showHistory(desk.host.history());
  document.body.dataset.items = String(board.items.length);
  showNext(board);
  if (document.body.dataset.state === "listening") {
    byId("go").querySelector(".go-label").textContent = desk.text.name && desk.text.wish ? "Finish the card" : "Stop";
  }
}

/** Lights the line the next words go to, and says so. */
function showNext(board = desk.host?.board()) {
  if (desk.openField) return card.showActive(desk.openField);
  const field = desk.chosen ?? (board ? nextField(board, new Set(desk.pending.values())) : "name");
  card.showActive(field);
  if (document.body.dataset.state === "listening" && desk.ready) {
    say(field === "name" ? "Listening. Say your name." : desk.text.wish ? "Listening. Say more, or press Finish." : "Listening. Now say your wish.");
  }
  return field;
}

/** The board's items in spoken order, so that a late answer's words stand where they were said. */
function inSpokenOrder(board) {
  const byItem = new Map(board.items.map((item) => [item.id, item]));
  const ordered = (board.spokenOrder ?? []).map((id) => byItem.get(id)).filter(Boolean);
  return ordered.length === board.items.length ? ordered : board.items;
}

function startDictation(kind) {
  const recognisers = kind === "typed" ? ["typed"] : ["zipformer", ...(chosenSecond() === "none" ? [] : [chosenSecond()])];
  const settings = settingsFor({ recognisers, secondHearing: recognisers.length > 1, liveWords: kind !== "typed" });
  const ears = kind === "typed" ? typedEars(desk.typed) : modelEars;
  let host;
  host = new Host(settings, desk.assigned, ears, (step) => onStep(step, host));
  desk.host = host;
  host.begin();
  window.shrutiLab = { host, desk }; // For the browser tests and the curious.
}

/** Puts the last card away and lays out a fresh one. */
function freshCard() {
  clearTimeout(desk.quietTimer);
  try {
    desk.host?.free();
  } catch {
    // Already freed.
  }
  Object.assign(desk, {
    host: undefined,
    segmenter: undefined,
    capture: undefined,
    input: undefined,
    ready: false,
    stopping: false,
    chosen: desk.chosen,
    openField: undefined,
    nextTypedPart: 0,
    base: 0,
    troubles: [],
    frames: 0,
    heardFrom: Infinity,
    heardTo: 0,
    text: { name: "", wish: "" },
  });
  for (const map of [desk.assigned, desk.pending, desk.doubts, desk.personText, desk.typed, desk.times]) map.clear();
  desk.tape.clear();
  record.clearRecord();
  record.showQuestions([], () => undefined);
  card.clearCard();
  showNext();
  byId("after").hidden = true;
}

// ---- Sound in -----------------------------------------------------------------------------------------------------

function segmenterFor() {
  return new Segmenter(
    { pauseMs: 700 },
    {
      onOpen: (part) => {
        const field = desk.chosen ?? nextField(desk.host.board(), new Set(desk.pending.values()));
        desk.chosen = undefined;
        desk.assigned.set(part, field);
        desk.pending.set(part, field);
        desk.openField = field;
        card.showActive(field);
        clearTimeout(desk.quietTimer);
      },
      onFrame: (part, partStart, offset, pcm) => desk.host?.sound(part, partStart, offset, pcm),
      onCut: (part, partStart, length) => {
        const tooShort = length < 4_800;
        desk.openField = undefined;
        if (tooShort) desk.pending.delete(part);
        else {
          desk.heardFrom = Math.min(desk.heardFrom, partStart);
          desk.heardTo = Math.max(desk.heardTo, partStart + length);
        }
        desk.host?.command(tooShort ? { kind: "discard", part } : { kind: "cut", part, partStart, length });
        if (!desk.host?.finished) showNext();
      },
      onLevel: record.showLevel,
    },
  );
}

function onFrame(pcm, offset) {
  desk.frames += 1;
  const at = desk.base + offset;
  if (!desk.ready) {
    desk.segmenter.listen(pcm);
    return;
  }
  desk.tape.write(pcm, at);
  desk.segmenter.frame(pcm, at);
}

/** Starts a card from the microphone or a sample. Everything before the first `await` runs inside the press. */
async function startVoice(sample) {
  freshCard();
  hideTrouble();
  desk.mode = sample ? "sample" : "voice";
  const prepared = prepare();
  let input;
  setState(sample ? "loading" : "asking");
  if (!sample) say("Asking the browser for the microphone…");
  try {
    input = sample ? sampleTrack(sample, true) : await openMicrophone();
  } catch (error) {
    prepared.dispose();
    return fail(error, await microphonePermission());
  }
  desk.input = input;
  desk.segmenter = segmenterFor();
  window.shrutiLab = { desk };
  setState("loading");
  say(sample ? `Getting ready to play ${sample.title}'s sample.` : "The microphone is on. Getting the ear ready: the first time, the model downloads once.");
  try {
    // The capture starts at once, while the press is fresh: the browser lets sound start, and the ring shows the
    // microphone hears you even while the model downloads.
    desk.capture = await startCapture(prepared, input, onFrame, (trouble) => {
      desk.troubles.push(trouble);
      say(`The capture reported ${trouble}; the engine is told where sound is missing.`);
    });
  } catch (error) {
    return fail(error);
  }
  const ended = () => {
    if (desk.host && !desk.host.finished && !desk.stopping) {
      if (desk.mode === "voice") say("The microphone stopped (unplugged or switched off). Here is what was heard.");
      void finish();
    }
  };
  desk.capture.done.then(ended, ended);
  try {
    await loadModels(["zipformer", ...(chosenSecond() === "none" ? [] : [chosenSecond()])]);
  } catch (error) {
    await desk.capture.stop();
    return fail(error);
  }
  if (desk.stopping || !desk.capture) return;
  startDictation("voice");
  desk.ready = true;
  setState("listening");
  showNext();
  if (sample) {
    say(`Playing ${sample.title}'s sample, a synthesized voice, into the microphone's path.`);
    input.ended.then(() => void finish());
    try {
      await input.play();
    } catch (error) {
      await desk.capture.stop();
      return fail(error);
    }
  } else {
    // Silence for a while usually means the wrong microphone, or a muted one.
    desk.quietTimer = setTimeout(() => {
      if (document.body.dataset.state === "listening" && desk.assigned.size === 0 && desk.troubles.length === 0) {
        say("I hear nothing yet. Is the right microphone chosen, and not muted? Speak up a little, then pause.");
      }
    }, 8_000);
  }
}

async function finish() {
  if (!desk.host || desk.host.finished || desk.stopping) {
    if (!desk.host) {
      // Stopped before the model was ready: nothing to finish.
      desk.stopping = true;
      await desk.capture?.stop();
      setState("idle");
      say("Stopped. Press Start when you are ready.");
    }
    return;
  }
  desk.stopping = true;
  clearTimeout(desk.quietTimer);
  setState("finishing");
  say("Finishing: the last words are being heard.");
  await desk.capture?.stop();
  desk.segmenter?.cut();
  const nextPart = desk.mode === "typed" ? desk.nextTypedPart : (desk.segmenter?.nextPart ?? 0);
  desk.host.command({ kind: "stop", nextPart });
}

function onFinished() {
  desk.capture = undefined;
  card.showGhost(null, "");
  record.clearTape();
  setTimeout(() => {
    redraw();
    if (!desk.text.name && !desk.text.wish) {
      setState("idle");
      showNext();
      if (desk.mode === "voice") {
        say("Nothing was heard. Check that the right microphone is chosen and not muted, then press Start and speak up.");
        showTrouble({ title: "Nothing was heard.", text: "Try again, or type your card, or play a sample." });
      } else say("Nothing was heard.");
      return;
    }
    card.showActive(null);
    setState("done");
    const unsure = document.querySelectorAll('#card .words[data-unsure="yes"]').length;
    say(
      `Your card is ready. Every word heard is on it${unsure ? `; ${unsure === 1 ? "one part is" : `${unsure} parts are`} marked where the engine is unsure` : ""}. Double-click a word to correct it.`,
    );
    card.celebrate();
  }, 0);
}

function fail(error, permission) {
  const why = explain(error, permission);
  desk.stopping = true;
  void desk.capture?.stop();
  setState("idle");
  say(why.title);
  showTrouble(why);
}

function showTrouble({ title, text }) {
  byId("trouble-title").textContent = title;
  byId("trouble-text").textContent = text;
  byId("fallback").hidden = false;
}

function hideTrouble() {
  byId("fallback").hidden = true;
}

// ---- Typed --------------------------------------------------------------------------------------------------------

function startTyping() {
  if (desk.capture) return;
  freshCard();
  hideTrouble();
  desk.mode = "typed";
  setState("typing");
  say("Type your name and your wish on the card, then press “Put it on the card”.");
  byId("type-name").focus();
}

function putTyped() {
  const name = byId("type-name").value.trim();
  const wish = byId("type-wish").value.trim();
  if (!name && !wish) {
    say("Type your name or your wish first.");
    byId("type-name").focus();
    return;
  }
  startDictation("typed");
  desk.ready = true;
  let clock = 0;
  for (const [field, text] of [["name", name], ["wish", wish]]) {
    if (!text) continue;
    const part = desk.nextTypedPart++;
    desk.assigned.set(part, field);
    desk.pending.set(part, field);
    desk.typed.set(part, text);
    const pcm = typedSound(text);
    for (let offset = 0; offset < pcm.length; offset += 320) desk.host.sound(part, clock, offset, pcm.subarray(offset, offset + 320));
    desk.host.command({ kind: "cut", part, partStart: clock, length: pcm.length });
    clock += pcm.length + 8_000;
  }
  void finish();
}

// ---- The page -----------------------------------------------------------------------------------------------------

const LABELS = {
  idle: "Start",
  asking: "Allow the microphone…",
  loading: "Getting ready…",
  listening: "Stop",
  finishing: "Finishing…",
  done: "Start a new card",
  typing: "Put it on the card",
};

function setState(state) {
  document.body.dataset.state = state;
  const go = byId("go");
  go.querySelector(".go-label").textContent = LABELS[state];
  go.disabled = state === "asking" || state === "finishing";
  go.setAttribute("aria-pressed", state === "listening" ? "true" : "false");
  byId("after").hidden = state !== "done";
  // A typed card has no sound to play back.
  byId("replay").hidden = !(desk.heardTo > desk.heardFrom);
  for (const input of document.querySelectorAll('input[name="second"]')) {
    input.disabled = !["idle", "done", "typing"].includes(state);
  }
  for (const button of document.querySelectorAll(".sample, #type-it, .type-it")) {
    button.disabled = !["idle", "done", "typing"].includes(state);
  }
}

function onGo() {
  const state = document.body.dataset.state;
  if (state === "typing") return putTyped();
  if (state === "listening" || state === "loading") return void finish();
  if (state === "idle" || state === "done") return void startVoice();
}

function replay() {
  if (!(desk.heardTo > desk.heardFrom)) return say("There is no sound to play back: this card was typed.");
  const pcm = desk.tape.read(desk.heardFrom, desk.heardTo);
  if (!pcm) return say("The sound is no longer on this page.");
  void play(pcm);
}

async function keepCard() {
  try {
    const blob = await drawKeepsake({ name: desk.text.name, wish: desk.text.wish, year });
    const how = await keep(blob, year);
    if (how === "saved") say("Saved as a picture in your downloads. It was drawn in this browser; nothing was uploaded.");
    if (how === "shared") say("Shared. Happy New Year!");
  } catch (error) {
    say(`The picture could not be made: ${error?.message ?? error}`);
  }
}

async function setUp() {
  byId("year").textContent = String(year);
  byId("seal-year").textContent = String(year);
  byId("go").addEventListener("click", onGo);
  for (const button of document.querySelectorAll(".sample")) {
    button.addEventListener("click", () => void startVoice(samples.find((sample) => sample.id === button.dataset.sample)));
  }
  for (const button of document.querySelectorAll("#type-it, .type-it")) button.addEventListener("click", startTyping);
  byId("type-name").addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      byId("type-wish").focus();
    }
  });
  byId("type-wish").addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      putTyped();
    }
  });
  byId("save").addEventListener("click", () => void keepCard());
  byId("replay").addEventListener("click", replay);
  byId("again").addEventListener("click", () => {
    freshCard();
    setState("idle");
    say("A fresh card. Press Start, say your name, pause, then say your wish.");
  });
  for (const input of document.querySelectorAll('input[name="second"]')) {
    input.addEventListener("change", () => {
      document.querySelector('.model[data-model="moonshine"]').hidden = chosenSecond() !== "moonshine";
    });
  }
  byId("history-box").addEventListener("toggle", () => {
    if (byId("history-box").open && desk.host) showHistory(desk.host.history());
  });
  byId("forget").addEventListener("click", async () => {
    await forgetPinned();
    say("The downloaded models are forgotten. The next start fetches them again.");
  });
  card.wireLines((field) => {
    const state = document.body.dataset.state;
    if (state === "typing") return byId(field === "name" ? "type-name" : "type-wish").focus();
    if (state === "done" || state === "finishing") return;
    desk.chosen = field;
    showNext();
    say(`The next words go to ${FIELD_WORDS[field]}.`);
  });
  card.wireCorrections((id, text) => {
    desk.personText.set(id, text);
    if (desk.host && !desk.host.finished) desk.host.command({ kind: "edited", items: [id] });
    redraw();
  });
  showNext();
  setState("idle");
  // Say at once when the microphone cannot work here, instead of after a press.
  if (!microphoneReachable()) {
    showTrouble(explain(Object.assign(new Error("no mediaDevices"), { name: "Unreachable" })));
  } else if ((await microphonePermission()) === "denied") {
    showTrouble(explain(Object.assign(new Error("denied"), { name: "NotAllowedError" }), "denied"));
  }
}

void setUp();
