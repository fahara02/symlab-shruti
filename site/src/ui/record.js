/**
 * The rest of the desk: the tape of live words, the slips of committed phrases, the questions, and the engine's
 * roll of events, wishes and failures.
 */
import { el } from "./form.js";

const byId = (id) => document.getElementById(id);

// ---- The tape --------------------------------------------------------------------------------------------------

const tape = { cut: "", settled: "", moving: "" };

function drawTape() {
  const words = byId("tape-words");
  const parts = [];
  if (tape.cut) parts.push(el("span", { class: "tape-cut", text: tape.cut }));
  if (tape.settled) parts.push(el("span", { class: "tape-settled", text: `${tape.settled} ` }));
  if (tape.moving) parts.push(el("span", { class: "tape-moving", text: tape.moving }));
  if (parts.length === 0) parts.push(el("span", { class: "tape-hint", text: "Live words run here while you speak." }));
  words.replaceChildren(...parts);
}

/** Live words of the open part: the settled stand still, the moving may change. */
export function showLive(live) {
  tape.settled = live.settled;
  tape.moving = live.moving;
  drawTape();
}

/** A phrase was committed: it is cut from the tape. */
export function cutTape(text) {
  tape.cut = text.split(/\s+/).slice(-8).join(" ");
  tape.settled = "";
  tape.moving = "";
  drawTape();
}

export function clearTape() {
  tape.cut = tape.settled = tape.moving = "";
  drawTape();
}

export function showLevel(level, speaking) {
  const height = Math.min(100, Math.round(Math.sqrt(level) * 260));
  byId("level").firstElementChild.style.height = `${height}%`;
  document.body.dataset.speaking = speaking ? "yes" : "no";
}

// ---- Slips: committed phrases in spoken order ------------------------------------------------------------------

const DOUBTS = {
  provisional: "fallback",
  lowConfidence: "low confidence",
  unchecked: "not heard twice",
  disputed: "heard two ways",
  unasked: "not asked",
};

/** One numbered slip for how a part ended. `onUndo(part)` takes a phrase out. */
export function addSlip(event, recogniserName, onUndo) {
  const list = byId("slips");
  let item;
  if (event.kind === "phrase") {
    const { phrase } = event;
    const doubts = Object.entries(DOUBTS).filter(([key]) => phrase.doubt[key]);
    const meta = el(
      "div",
      { class: "slip-meta" },
      el("span", { text: `heard by ${recogniserName(phrase.recogniser)}` }),
      ...doubts.map(([, label]) => el("span", { class: "stamp confirm", text: label })),
    );
    if (phrase.gaps.length) meta.append(el("span", { class: "stamp refused", text: `${phrase.gaps.length} gaps` }));
    const undo = el("button", { type: "button", text: "undo" });
    undo.addEventListener("click", () => onUndo(phrase.part));
    meta.append(undo);
    item = el("li", { "data-part": String(phrase.part) }, el("span", { text: phrase.text || "(no speech heard)" }), meta);
  } else {
    const part = event.part ?? event.notHeard?.part ?? event.missing?.part;
    const why = {
      notHeard: () => `not heard: ${event.notHeard.reason}`,
      discarded: () => "discarded: too short to be speech",
      missing: () => "missing: never arrived",
    }[event.kind]();
    item = el("li", { class: "other", "data-part": String(part) }, el("span", { text: why }));
  }
  item.dataset.slipPart = item.dataset.part;
  list.append(item);
  list.scrollTop = list.scrollHeight;
  byId("slips-count").textContent = String(list.querySelectorAll("li:not(.refusal)").length);
}

const REFUSALS = {
  phantom: "a phrase models invent over silence",
  repeats: "the same words over and over, a decoding loop",
  foreignScript: "letters of a script the language does not use",
  tooManyWords: "more words than the sound can hold",
  tooLong: "too long",
  controlCharacters: "control characters",
};

/** An answer the engine refused before it counted: shown on the slips, since the part is then heard again. */
export function addRefusal(failure, recogniserName) {
  const list = byId("slips");
  const why = REFUSALS[failure.why] ?? failure.why;
  const text = `answer of ${recogniserName(failure.recogniser)} refused: ${why}. The next recogniser is asked.`;
  list.append(el("li", { class: "other refusal", "data-part": String(failure.part) }, el("span", { text })));
  list.scrollTop = list.scrollHeight;
}

/** Strikes out a slip whose phrase was undone. */
export function strikeSlip(part) {
  const slip = document.querySelector(`#slips li[data-part="${part}"]:not(.other)`);
  if (slip) {
    slip.style.textDecoration = "line-through";
    slip.style.opacity = "0.55";
    slip.querySelector("button")?.remove();
  }
}

// ---- Questions -----------------------------------------------------------------------------------------------

/** Draws the open questions. `onReply(id, reply)` sends the person's answer. */
export function showQuestions(questions, onReply) {
  const box = byId("questions");
  byId("questions-count").textContent = String(questions.length);
  if (questions.length === 0) {
    box.replaceChildren(
      el("p", { class: "empty", text: "When two hearings differ in a side, a number or a “no”, you decide here." }),
    );
    return;
  }
  box.replaceChildren(...questions.map((question) => questionCard(question, onReply)));
}

function questionCard(question, onReply) {
  const said = question.kind === "heardOnce" ? "Only one hearing has words here." : "The two hearings differ here.";
  const options = el("div", { class: "options" });
  question.options.forEach((option, index) => {
    const button = el("button", { type: "button", text: option || "(nothing)" });
    button.title = index === 0 ? "Keep the words as first heard" : "Take what the second hearing wrote";
    button.addEventListener("click", () => onReply(question.id, { kind: "choose", option: index }));
    options.append(button);
  });
  const dismiss = el("button", { type: "button", class: "dismiss", text: "leave as heard" });
  dismiss.addEventListener("click", () => onReply(question.id, { kind: "dismiss" }));
  options.append(dismiss);
  const input = el("input", { type: "text", "aria-label": "Type the right words", placeholder: "or type it" });
  const typed = el("form", {}, input, el("button", { type: "submit", text: "use" }));
  typed.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim()) onReply(question.id, { kind: "typed", text: input.value.trim() });
  });
  return el(
    "div",
    { class: "question", "data-question": String(question.id) },
    el("p", {}, el("span", { class: "stamp query", text: `query ${question.id}` }), ` Slip ${question.part}. ${said}`),
    options,
    typed,
  );
}

// ---- The roll --------------------------------------------------------------------------------------------------

const quote = (text) => `“${text}”`;
const placeText = (place) => (place.kind === "field" ? `${place.field}${place.row ? ` line ${place.row}` : ""}` : "not placed");

function changeText(change) {
  if (change.kind === "removed") return `−${change.id}`;
  const { item } = change;
  const sign = change.kind === "added" ? "+" : "~";
  return `${sign}${item.id} ${placeText(item.place)}${item.certainty === "toConfirm" ? " (to confirm)" : ""}`;
}

/** A line for each kind of event; the heard text is shown, since it is the person's own page. */
const EVENT_TEXT = {
  started: (event, names) =>
    `recognisers ${event.settings.recognisers.map((r) => r.name).join(", ")}; ${event.settings.fieldCount} fields; ` +
    `second hearing ${event.settings.secondHearing ? "on" : "off"}${names ? "" : ""}`,
  phrase: ({ phrase }, names) => {
    const doubts = Object.keys(DOUBTS).filter((key) => phrase.doubt[key]);
    return `part ${phrase.part} ${quote(phrase.text)} by ${names(phrase.recogniser)}${doubts.length ? `; ${doubts.join(", ")}` : ""}`;
  },
  notHeard: ({ notHeard }) => `part ${notHeard.part}: ${notHeard.reason}`,
  discarded: (event) => `part ${event.part}`,
  missing: ({ missing }) => `part ${missing.part}, samples ${missing.from} to ${missing.to ?? "?"}`,
  languageSet: (event) => `${event.code} from part ${event.from}`,
  focusSet: ({ focus }) => (focus.field ? `cursor at ${focus.field}${focus.row ? ` line ${focus.row}` : ""}` : "no cursor"),
  undone: (event) => `part ${event.part}${event.kept.length ? `; yours kept: ${event.kept.join(", ")}` : ""}`,
  edited: (event) => `items ${event.items.join(", ")} are yours now`,
  placed: ({ placement }) => `revision ${placement.revision}: ${placement.changes.map(changeText).join(", ") || "no change"}`,
  asked: ({ question }) => `query ${question.id} on part ${question.part}: ${question.options.map(quote).join(" or ")}`,
  answered: (event) =>
    `query ${event.question}: ${event.reply.kind === "choose" ? `option ${event.reply.option}` : event.reply.kind}`,
  stopping: (event) => `waiting for parts before ${event.nextPart}`,
  leftNotPlaced: (event) => `placements refused twice (${event.why}); the words wait in “not placed”`,
  finished: (event) => `${event.phrases} phrases, revision ${event.revision}`,
  paused: () => "",
  unpaused: () => "",
  rebuilt: (event) => `epoch ${event.epoch}`,
  spoken: (event) => `part ${event.part} was a command: ${event.command}`,
  corrected: ({ target, with: by }) =>
    `word ${target.words.start} of ${sourceText(target.source)} replaced by ${sourceText(by.source)}`,
};

function sourceText(source) {
  return source.kind === "part" ? `part ${source.part}` : `amendment ${source.amendment}`;
}

const WISH_TEXT = {
  hear: (wish, names) =>
    `part ${wish.part} to ${names(wish.recogniser)}${wish.second ? " (second hearing)" : ""}, ${wish.samples} samples`,
  readLive: (wish) => `part ${wish.part} so far, ${wish.samples} samples`,
  place: (wish) => `after revision ${wish.ownerRevision}${wish.refused ? `; the last was refused: ${wish.refused}` : ""}`,
  forget: (wish) => `wish ${wish.id.number}`,
};

function failureText(failure, names) {
  const parts = [];
  if (failure.part !== undefined) parts.push(`part ${failure.part}`);
  if (failure.recogniser !== undefined) parts.push(names(failure.recogniser));
  if (failure.why !== undefined) parts.push(String(failure.why));
  if (failure.count !== undefined) parts.push(`${failure.count} words`);
  return parts.join(", ");
}

function logLine(className, seq, at, kind, what) {
  return el(
    "li",
    { class: className },
    el("span", { class: "seq", text: seq }),
    el("span", { class: "at", text: at }),
    el("span", { class: "kind", text: kind }),
    el("span", { class: "what", text: what }),
  );
}

/** Adds a step to the roll: its events, and its wishes and failures, which are not numbered. */
export function logStep(step, now, names) {
  const log = byId("log");
  const lines = [];
  for (const event of step.events) {
    lines.push(logLine("event", `#${event.seq}`, `${(event.at / 1000).toFixed(2)} s`, event.kind, EVENT_TEXT[event.kind]?.(event, names) ?? ""));
  }
  const at = `${(now / 1000).toFixed(2)} s`;
  for (const wish of step.wishes) lines.push(logLine("wish", "wish", at, wish.kind, WISH_TEXT[wish.kind](wish, names)));
  for (const failure of step.failures) lines.push(logLine("failure", "fault", at, failure.kind, failureText(failure, names)));
  if (step.answer.kind === "refused" || step.answer.kind === "fault") {
    lines.push(logLine("failure", "answer", at, step.answer.kind, JSON.stringify(step.answer.why ?? step.answer.rule)));
  }
  if (lines.length === 0) return;
  const follow = log.scrollTop + log.clientHeight >= log.scrollHeight - 8;
  log.append(...lines);
  while (log.children.length > 600) log.firstElementChild.remove();
  if (follow) log.scrollTop = log.scrollHeight;
}

export function clearRecord() {
  byId("slips").replaceChildren();
  byId("slips-count").textContent = "0";
  byId("log").replaceChildren();
  clearTape();
}
