/**
 * The Tape Room: a person speaks, Ison captures 16 kHz frames, a local model hears each part, and Shruti's engine
 * commits the phrases in order and checks where the words are placed. This file wires the page together.
 */
import { Host, settingsFor } from "./engine.js";
import { Hearing, RECOGNISERS } from "./hearing/hearing.js";
import { forgetPinned } from "./hearing/fetch-pinned.js";
import { clips } from "./hearing/sources.js";
import { layouts } from "./layouts.js";
import { Segmenter } from "./sound/segmenter.js";
import { Tape, play } from "./sound/tape.js";
import { wordTimes } from "./hearing/word-times.js";
import { explain, prepare, startCapture } from "./sound/capture.js";
import { TYPED_PRESETS, typedEars, typedSound } from "./typed.js";
import { drawForm, pasteItems, showFocus, wireCorrections, wireFocus, wirePlayback } from "./ui/form.js";
import * as record from "./ui/record.js";
import { showHistory, showReadiness } from "./ui/sign.js";

const byId = (id) => document.getElementById(id);
const chosen = (name) => document.querySelector(`input[name="${name}"]:checked`).value;
const say = (text) => (byId("status").textContent = text);
const megabytes = (bytes) => `${(bytes / 1_000_000).toFixed(1)} MB`;

/** Everything about the dictation now on the desk. */
const desk = {
  layout: layouts[0],
  host: undefined,
  segmenter: undefined,
  capture: undefined,
  /** Samples used so far on the dictation's clock; each capture continues after the last. */
  clock: 0,
  personText: new Map(),
  typed: new Map(),
  /** The page's own copy of the sound, for playing back what was said; never sent anywhere. */
  tape: new Tape(),
  /** Where each word of each part was said, from the phrases: part -> [{ from, to }] on the clock. */
  times: new Map(),
  stopping: false,
};

const hearing = new Hearing(new URL("./hearing-worker.js", import.meta.url), onModelProgress);
const progress = new Map();

/** Progress of every file of every model, summed per model, the runtime included. */
function onModelProgress(model, file, loaded, total) {
  progress.set(`${model}:${file}`, { loaded, total });
  let sumLoaded = 0;
  let sumTotal = 0;
  for (const [key, value] of progress) {
    if (!key.startsWith(`${model}:`)) continue;
    sumLoaded += value.loaded;
    sumTotal += value.total;
  }
  const row = document.querySelector(`.model[data-model="${model}"]`);
  row.querySelector(".meter span").style.width = `${Math.min(100, (100 * sumLoaded) / Math.max(1, sumTotal))}%`;
  row.querySelector(".model-state").textContent = `${megabytes(sumLoaded)} of ${megabytes(sumTotal)}, checked as it lands`;
}

function markModel(model, state, text) {
  const row = document.querySelector(`.model[data-model="${model}"]`);
  row.dataset.state = state;
  row.querySelector(".model-state").textContent = text;
}

async function loadModels(names) {
  const wanted = [...new Set(names.map((name) => RECOGNISERS[name].model))];
  for (const model of wanted) {
    if (hearing.isReady(Object.keys(RECOGNISERS).find((name) => RECOGNISERS[name].model === model))) continue;
    markModel(model, "loading", "loading…");
    say(`Loading ${model === "moonshine" ? "Moonshine tiny" : "Zipformer small"}: fetched from its publisher, checked by SHA-256, kept in this browser.`);
    try {
      await hearing.load(model);
      markModel(model, "ready", "ready, checked");
    } catch (error) {
      markModel(model, "failed", "could not load");
      throw error;
    }
  }
}

// ---- The engine's side -------------------------------------------------------------------------------------------

function recogniserName(index) {
  const name = desk.host?.settings.recognisers[index]?.name;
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

function onStep(step, cause) {
  const now = desk.host.now();
  record.logStep(step, now, recogniserName);
  for (const live of step.live) record.showLive(live);
  for (const note of step.notes) if (note.kind === "cutByEngine") desk.segmenter?.cutByEngine(note.part);
  for (const failure of step.failures) if (failure.kind === "answerRefused") record.addRefusal(failure, recogniserName);
  for (const event of step.events) onEvent(event);
  if (step.events.length > 0) redraw();
  if (cause === "start") say(readyText());
}

function onEvent(event) {
  if (["phrase", "notHeard", "discarded", "missing"].includes(event.kind)) {
    record.addSlip(event, recogniserName, (part) => desk.host?.command({ kind: "undo", part }));
    if (event.kind === "phrase") {
      record.cutTape(event.phrase.text);
      if (event.phrase.times.length > 0) desk.times.set(event.phrase.part, event.phrase.times);
    }
  }
  if (event.kind === "undone") record.strikeSlip(event.part);
  if (event.kind === "finished") {
    say(`Finished: ${event.phrases} phrases. Every word is in a field, in “not placed”, or taken out by you.`);
    desk.tape.clear();
    desk.times.clear();
    setState("idle");
  }
}

function redraw() {
  const board = desk.host.board();
  pasteItems(inSpokenOrder(board), desk.personText, desk.layout, board.reading);
  showFocus(board.focus);
  record.showQuestions(board.questions, (question, reply) => desk.host.command({ kind: "answer", question, reply }));
  showReadiness(desk.host.readiness());
  if (byId("history-box").open) showHistory(desk.host.history());
  document.body.dataset.items = String(board.items.length);
}

/** The board's items in spoken order, so that a late answer's words stand where they were said. */
function inSpokenOrder(board) {
  const byId = new Map(board.items.map((item) => [item.id, item]));
  const ordered = (board.spokenOrder ?? []).map((id) => byId.get(id)).filter(Boolean);
  return ordered.length === board.items.length ? ordered : board.items;
}

/** The sound an item's words were said in, from the page's tape, or undefined when it is not there. */
function soundOfItem(item) {
  let from = Infinity;
  let to = -Infinity;
  for (const span of item.spans) {
    const times = span.source.kind === "part" ? desk.times.get(span.source.part) : undefined;
    if (!times) return undefined;
    for (let word = span.words.start; word < span.words.end; word++) {
      const time = times[word];
      if (!time) return undefined;
      from = Math.min(from, time.from);
      to = Math.max(to, time.to);
    }
  }
  return Number.isFinite(from) ? desk.tape.read(from, to) : undefined;
}

function readyText() {
  if (chosen("source") === "typed") return "Type what each hearing heard, then press “Hear it”.";
  if (chosen("source") === "clips") return "Playing the clip into the capture, exactly as a microphone would.";
  return "Listening. Speak, and pause between thoughts: each pause cuts a part.";
}

function startDictation() {
  const source = chosen("source");
  const second = chosen("second");
  const recognisers =
    source === "typed" ? ["first", "second"] : ["zipformer", ...(second === "none" ? [] : [second])];
  const settings = settingsFor({
    layout: desk.layout,
    recognisers,
    secondHearing: recognisers.length > 1,
    // Typed hearings have no sound to read live words from.
    liveWords: source !== "typed",
  });
  record.clearRecord();
  desk.tape.clear();
  desk.times.clear();
  desk.personText.clear();
  desk.typed.clear();
  desk.clock = 0;
  desk.nextTypedPart = 0;
  const ears = source === "typed" ? typedEars(desk.typed) : modelEars;
  desk.segmenter = undefined;
  desk.stopping = false;
  desk.host = new Host(settings, desk.layout, ears, onStep);
  desk.host.begin();
  window.shrutiLab = { host: desk.host }; // For the browser tests and the curious.
  if (desk.pendingFocus?.field) desk.host.command({ kind: "focus", ...desk.pendingFocus });
  desk.pendingFocus = undefined;
}

// ---- Sound in ---------------------------------------------------------------------------------------------------

function segmenterFor(host) {
  return new Segmenter(
    { pauseMs: 650 },
    {
      onOpen: () => undefined,
      onFrame: (part, partStart, offset, pcm) => host.sound(part, partStart, offset, pcm),
      onCut: (part, partStart, length) => {
        const tooShort = length < 4_800;
        host.command(tooShort ? { kind: "discard", part } : { kind: "cut", part, partStart, length });
      },
      onLevel: record.showLevel,
    },
  );
}

async function listen() {
  const source = chosen("source");
  const clip = clips.find((candidate) => candidate.id === byId("clip").value) ?? clips[0];
  desk.segmenter ??= segmenterFor(desk.host);
  const base = desk.clock;
  let last = base;
  const session = await startCapture(
    { source, clip, audible: byId("audible").checked },
    (pcm, offset) => {
      last = base + offset + pcm.length;
      desk.tape.write(pcm, base + offset);
      desk.segmenter.frame(pcm, base + offset);
    },
    (trouble) => say(`The capture reported ${trouble}; the engine is told where sound is missing.`),
  );
  desk.capture = session;
  setState("listening");
  say(readyText());
  const finished = () => {
    desk.segmenter?.cut();
    desk.clock = last + 1_600; // A little quiet between captures on the dictation's clock.
    desk.capture = undefined;
    if (desk.host && !desk.host.finished && !desk.stopping) setState("open");
  };
  session.done.then(finished, finished);
  session.ended.then(() => session.stop());
}

async function go() {
  if (desk.capture) {
    await desk.capture.stop();
    return;
  }
  const source = chosen("source");
  setState("loading");
  try {
    if (source !== "typed") await loadModels(["zipformer", ...(chosen("second") === "none" ? [] : [chosen("second")])]);
    if (!desk.host || desk.host.finished) startDictation();
    if (source === "typed") {
      setState("open");
      say(readyText());
      return;
    }
    await listen();
  } catch (error) {
    say(explain(error));
    setState(desk.host && !desk.host.finished ? "open" : "idle");
  }
}

function hearTyped() {
  try {
    if (!desk.host || desk.host.finished) startDictation();
  } catch (error) {
    return say(String(error?.message ?? error));
  }
  const first = byId("typed-first").value.trim();
  const second = byId("typed-second").value.trim() || first;
  if (!first) return say("Type what the first hearing heard.");
  desk.segmenter = undefined;
  const part = desk.nextTypedPart++;
  desk.typed.set(part, [first, second]);
  const pcm = typedSound(first);
  const partStart = desk.clock;
  for (let offset = 0; offset < pcm.length; offset += 320) {
    desk.host.sound(part, partStart, offset, pcm.subarray(offset, offset + 320));
  }
  desk.clock += pcm.length + 8_000;
  desk.host.command({ kind: "cut", part, partStart, length: pcm.length });
  setState("open");
}

async function stopDictation() {
  if (!desk.host || desk.host.finished) return;
  desk.stopping = true;
  await desk.capture?.stop();
  desk.segmenter?.cut();
  const nextPart = chosen("source") === "typed" ? desk.nextTypedPart : (desk.segmenter?.nextPart ?? 0);
  setState("stopping");
  say("Stopping: the engine waits for every part still being heard, then writes the end.");
  desk.host.command({ kind: "stop", nextPart });
  desk.segmenter = undefined;
}

// ---- The page ---------------------------------------------------------------------------------------------------

function setState(state) {
  document.body.dataset.state = state;
  const go = byId("go");
  const typed = chosen("source") === "typed";
  const label = {
    idle: typed ? "Start a typed dictation" : "Start dictating",
    loading: "Loading…",
    listening: "Stop listening",
    open: typed ? "Dictation open" : chosen("source") === "clips" ? "Play another clip" : "Listen again",
    stopping: "Finishing…",
  }[state];
  go.querySelector(".go-label").textContent = label;
  go.disabled = state === "loading" || state === "stopping" || (typed && state === "open");
  byId("cut").disabled = state !== "listening";
  byId("stop").disabled = !(state === "listening" || state === "open");
  const busy = state !== "idle";
  for (const input of document.querySelectorAll('#panel input[name="layout"], #panel input[name="second"]')) {
    input.disabled = busy;
  }
  for (const input of document.querySelectorAll('#panel input[name="source"]')) input.disabled = busy;
}

function chooseLayout() {
  desk.layout = layouts.find((layout) => layout.id === chosen("layout"));
  drawForm(desk.layout);
  pasteItems([], desk.personText, desk.layout);
  record.showQuestions([], () => undefined);
}

function chooseSource() {
  const source = chosen("source");
  byId("clip-picker").hidden = source !== "clips";
  byId("typed").hidden = source !== "typed";
  for (const input of document.querySelectorAll('input[name="second"]')) input.closest("label").hidden = source === "typed";
  document.querySelector("#seconds legend").textContent =
    source === "typed" ? "Heard twice: by what you type" : "Hear each part twice?";
  setState("idle");
}

function chooseSecond() {
  document.querySelector('.model[data-model="moonshine"]').hidden = chosen("second") !== "moonshine";
}

function setUp() {
  for (const clip of clips) byId("clip").append(new Option(`${clip.title}: “${clip.said}”`, clip.id));
  for (const preset of TYPED_PRESETS) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = `${preset.first}  ≠  ${preset.second}`;
    button.addEventListener("click", () => {
      byId("typed-first").value = preset.first;
      byId("typed-second").value = preset.second;
      byId("typed-first").closest(".typed").querySelector("button#typed-say").focus();
    });
    byId("presets").append(button);
  }
  byId("panel").addEventListener("change", (event) => {
    if (event.target.name === "layout") chooseLayout();
    if (event.target.name === "source") chooseSource();
    if (event.target.name === "second") chooseSecond();
  });
  byId("panel").addEventListener("submit", (event) => event.preventDefault());
  byId("go").addEventListener("click", () => void go());
  byId("cut").addEventListener("click", () => desk.segmenter?.cut());
  byId("stop").addEventListener("click", () => void stopDictation());
  byId("typed-say").addEventListener("click", hearTyped);
  byId("history-box").addEventListener("toggle", () => {
    if (byId("history-box").open && desk.host) showHistory(desk.host.history());
  });
  byId("forget").addEventListener("click", async () => {
    await forgetPinned();
    say("The downloaded models and clips are forgotten. The next start fetches them again.");
  });
  wireFocus((field, row) => {
    if (desk.host && !desk.host.finished) desk.host.command({ kind: "focus", field, row, only: false });
    else {
      // No dictation yet: the cursor waits for the next one.
      desk.pendingFocus = { field, row, only: false };
      showFocus(desk.pendingFocus);
    }
  });
  wirePlayback(soundOfItem, (pcm) => void play(pcm));
  wireCorrections((id, text) => {
    desk.personText.set(id, text);
    desk.host?.command({ kind: "edited", items: [id] });
    redraw();
  });
  chooseLayout();
  chooseSource();
  chooseSecond();
  prepare();
}

setUp();
