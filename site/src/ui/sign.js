/**
 * The engine's word on whether a dictation is ready to sign, and its record read as a history. Both come from the
 * engine itself (`readiness()` and `history()`); this file only shows them.
 */
import { el } from "./form.js";

const byId = (id) => document.getElementById(id);
const plural = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/** The lines of what still needs the person, from a readiness. */
export function signLines(readiness) {
  const lines = [];
  if (readiness.broken) lines.push("The dictation broke a rule of its own: do not sign it.");
  if (readiness.questions.length) lines.push(`${plural(readiness.questions.length, "question")} to answer`);
  if (readiness.toConfirm.length) lines.push(`${plural(readiness.toConfirm.length, "slip")} to confirm`);
  const loose = readiness.notPlaced.length + readiness.shownNotPlaced.length;
  if (loose) lines.push(`${plural(loose, "run")} of words not placed`);
  if (readiness.notHeard.length) lines.push(`${plural(readiness.notHeard.length, "part")} not heard`);
  if (readiness.missing.length) lines.push(`${plural(readiness.missing.length, "run")} of sound that never arrived`);
  if (readiness.beingHeard.length) lines.push(`${plural(readiness.beingHeard.length, "part")} still being heard`);
  if (readiness.awaited) lines.push("sound still on its way");
  return lines;
}

/** Shows the readiness of the dictation on the desk. */
export function showReadiness(readiness) {
  const list = byId("sign");
  const state = byId("sign-state");
  list.replaceChildren();
  const lines = signLines(readiness);
  state.textContent = readiness.ready ? "ready" : "not yet";
  state.dataset.ready = readiness.ready ? "yes" : "no";
  if (readiness.ready) {
    const said = readiness.instructions.length ? ` (${plural(readiness.instructions.length, "instruction")} heard, counted)` : "";
    list.append(el("li", { class: "ready", text: `Nothing doubtful is left${said}.` }));
    return;
  }
  for (const line of lines) list.append(el("li", { text: line }));
}

/** Each voice command as a person would say what it did. */
export const COMMAND_WORDS = {
  undoLast: "scratch that",
  correctLast: "correct the last word",
  change: "change one word to another",
  nextRow: "next row",
  goTo: "go to a field",
};

const placeText = (place) => (place.kind === "field" ? `${place.field}${place.row ? ` row ${place.row}` : ""}` : place.kind === "instruction" ? "an instruction" : "not placed");

/** One history entry in plain words. */
export function historyLine(entry) {
  switch (entry.kind) {
    case "started": return `Started, in ${entry.language}.`;
    case "rebuilt": return `Rebuilt from its record (epoch ${entry.epoch}).`;
    case "heard": return `Heard part ${entry.part}: “${entry.text}”${Object.values(entry.doubt ?? {}).some(Boolean) ? ", with doubt" : ""}.`;
    case "notHeard": return `Part ${entry.part} was not heard (${entry.reason}).`;
    case "discarded": return `Part ${entry.part} was too short and let go.`;
    case "missing": return `Parts ${entry.first} to ${entry.last} never arrived.`;
    case "languageSet": return `Language set to ${entry.code} from part ${entry.from}.`;
    case "focusSet": return `The cursor moved to ${entry.focus?.field ?? "nowhere"}.`;
    case "paused": return "Paused.";
    case "unpaused": return "Carried on.";
    case "placed": return `“${entry.text}” ${entry.new ? "went to" : "stays in"} ${placeText(entry.place)}${entry.certainty === "toConfirm" ? ", to confirm" : ""}.`;
    case "removed": return `Slip ${entry.item} was taken away.`;
    case "undone": return `Part ${entry.part} was taken out.`;
    case "edited": return `You edited ${plural(entry.items.length, "slip")}; ${entry.items.length === 1 ? "it is" : "they are"} yours now.`;
    case "asked": return `Asked: ${entry.options.map((option) => `“${option}”`).join(" or ")}?${entry.recommended !== null && entry.recommended !== undefined ? ` (two of three hearings say “${entry.options[entry.recommended]}”)` : ""}`;
    case "answered": return `You answered question ${entry.question}.`;
    case "spoken": return `You said a command: “${COMMAND_WORDS[entry.command] ?? entry.command}”.`;
    case "corrected": return `You corrected “${entry.replaced}” to “${entry.with}”.`;
    case "leftNotPlaced": return `Placement refused twice (${entry.why}); the words wait in “not placed”.`;
    case "stopping": return "Stopping: waiting for every part still being heard.";
    case "finished": return `Finished: ${plural(entry.phrases, "phrase")}.`;
    default: return entry.kind;
  }
}

/** Shows the whole history. */
export function showHistory(entries) {
  const list = byId("history");
  list.replaceChildren(
    ...historyLines(entries).map(({ at, line }) => el("li", {}, el("span", { class: "at", text: `${(at / 1000).toFixed(1)} s` }), ` ${line}`)),
  );
}

/**
 * The history in plain words. An item placed again in the same place only to settle it reads as "confirmed now",
 * so a settled slip does not look like a repeat of the line before.
 */
export function historyLines(entries) {
  const seen = new Map();
  return entries.map((entry) => {
    let line = historyLine(entry);
    if (entry.kind === "placed") {
      const before = seen.get(entry.item);
      const samePlace = before && JSON.stringify(before.place) === JSON.stringify(entry.place);
      if (!entry.new && samePlace && before.certainty === "toConfirm" && entry.certainty === "certain") {
        line = `“${entry.text}” in ${placeText(entry.place)} is confirmed now.`;
      }
      seen.set(entry.item, { place: entry.place, certainty: entry.certainty });
    }
    return { at: entry.at, line };
  });
}
