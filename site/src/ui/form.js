/**
 * The paper form: its fields, the slips pasted in them, the cursor, and the person's corrections. It draws what the
 * engine's board holds; it never decides where a word goes.
 */
import { leafFields } from "../layouts.js";

const byId = (id) => document.getElementById(id);

function el(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attributes)) {
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else node.setAttribute(key, value);
  }
  node.append(...children);
  return node;
}

export { el };

function fieldCell(field, row) {
  return el(
    "div",
    {
      class: `field${field.tall ? " tall" : ""}`,
      "data-field": field.id,
      "data-row": String(row),
      "data-alone": field.alone ? "yes" : "no",
      tabindex: "0",
      role: "button",
      "aria-label": `${field.label}${row ? `, line ${row}` : ""}: put the cursor here`,
    },
    row ? "" : el("span", { class: "field-label", text: field.label }),
    el("div", { class: "field-body" }),
  );
}

function groupBlock(group) {
  const rows = el("div", { class: "rows" });
  rows.style.gridTemplateColumns = `2.4em minmax(0, 2.2fr) repeat(${group.fields.length - 1}, minmax(6.5em, 1fr))`;
  rows.append(el("div", { class: "row-head", text: "#" }));
  for (const field of group.fields) rows.append(el("div", { class: "row-head", text: field.label }));
  for (let row = 1; row <= group.rows; row++) {
    rows.append(el("div", { class: "row-number", text: String(row) }));
    for (const field of group.fields) rows.append(fieldCell(field, row));
  }
  return el("div", { class: "group" }, el("p", { class: "group-label", text: group.label }), rows);
}

/** Draws an empty form for a layout. */
export function drawForm(layout) {
  byId("serial").textContent = layout.serial;
  byId("form-title").textContent = layout.title;
  byId("form-hint").textContent = layout.hint;
  const fields = byId("fields");
  fields.replaceChildren();
  for (const field of layout.fields) fields.append(field.fields ? groupBlock(field) : fieldCell(field, 0));
}

/** Marks the field that holds the cursor. */
export function showFocus(focus) {
  for (const cell of document.querySelectorAll(".field")) {
    const here = cell.dataset.field === focus?.field && Number(cell.dataset.row) === (focus?.row ?? 0);
    cell.dataset.focus = here ? "yes" : "no";
  }
}

function stamp(kind, text) {
  return el("span", { class: `stamp ${kind}`, text });
}

/** The words heard behind each written form, so the slip can show both. */
function heardOf(form, heard) {
  const words = [];
  for (let index = form.span.words.start; index < form.span.words.end; index++) {
    words.push(heard.get(`${JSON.stringify(form.span.source)}#${index}`) ?? "?");
  }
  return words.join(" ");
}

/** One item as a slip of tape. */
/** Playback: how to find an item's sound, and how to play it. Set once by the page. */
const playback = { soundOf: () => undefined, play: () => undefined };

/**
 * Lets slips whose words have sound on the page's tape play it back.
 * @param {(item: object) => Int16Array | undefined} soundOf
 * @param {(pcm: Int16Array) => void} play
 */
export function wirePlayback(soundOf, play) {
  playback.soundOf = soundOf;
  playback.play = play;
}

function playButton(item) {
  if (item.owner !== "engine" || !playback.soundOf(item)) return undefined;
  const button = el("button", { type: "button", class: "slip-play", title: "Hear what was said", text: "▶" });
  button.setAttribute("aria-label", "Hear what was said");
  button.addEventListener("click", (event) => {
    event.stopPropagation();
    const pcm = playback.soundOf(item);
    if (pcm) playback.play(pcm);
  });
  return button;
}

export function slipOf(item, personText, heard = new Map()) {
  const owner = item.owner;
  const text = owner === "person" && personText.has(item.id) ? personText.get(item.id) : item.text;
  const slip = el(
    "span",
    {
      class: "slip",
      "data-item": String(item.id),
      "data-owner": owner,
      "data-certainty": item.certainty,
      "data-disputed": item.disputes.length > 0 ? "yes" : "no",
      title: owner === "person" ? "Yours: the engine will not change it" : "Double-click to correct",
    },
    el("span", { class: "slip-text", text }),
  );
  const forms = owner === "engine" ? (item.forms ?? []) : [];
  if (forms.length > 0) {
    const said = forms.map((form) => `${heardOf(form, heard)} → ${form.written} (${form.rule} rule)`).join("; ");
    slip.append(el("span", { class: "slip-heard", text: `heard: ${forms.map((form) => heardOf(form, heard)).join(", ")}` }));
    slip.title = `Written by the engine's named rules: ${said}`;
  }
  const listen = playButton(item);
  if (listen) slip.prepend(listen);
  if (owner === "person") slip.append(stamp("yours", "yours"));
  else if (item.disputes.length > 0) slip.append(stamp("query", "query"));
  else if (item.certainty === "toConfirm") slip.append(stamp("confirm", "to confirm"));
  return slip;
}

/**
 * Pastes the board's items: each in its field, or in the "not placed" tray.
 * @returns {number} how many items are not placed
 */
export function pasteItems(items, personText, layout, reading = []) {
  const heard = new Map(reading.map((word) => [`${JSON.stringify(word.source)}#${word.word}`, word.text]));
  const known = new Set(leafFields(layout).map((field) => field.id));
  for (const body of document.querySelectorAll(".field-body")) body.replaceChildren();
  const unplaced = byId("unplaced");
  unplaced.replaceChildren();
  let notPlaced = 0;
  const instructions = [];
  for (const item of items) {
    if (item.place.kind === "instruction") {
      instructions.push(item.text);
      continue;
    }
    const slip = slipOf(item, personText, heard);
    if (item.place.kind === "field" && known.has(item.place.field)) {
      const cell = document.querySelector(
        `.field[data-field="${CSS.escape(item.place.field)}"][data-row="${item.place.row}"] .field-body`,
      );
      if (cell) {
        cell.append(slip);
        continue;
      }
    }
    notPlaced += 1;
    unplaced.append(slip);
  }
  if (notPlaced === 0) {
    unplaced.append(el("p", { class: "empty", text: "Words with nowhere to go wait here. None is dropped. Headings you say steer the form and are counted, not written." }));
  }
  if (instructions.length > 0) {
    unplaced.append(el("p", { class: "instructions", text: `Heard as instructions, counted, not written: ${instructions.join(" · ")}` }));
  }
  byId("unplaced-count").textContent = String(notPlaced);
  return notPlaced;
}

/**
 * Lets the person correct a slip in place. `onEdited(id, text)` is called when the text changed.
 */
export function wireCorrections(onEdited) {
  const paper = byId("paper");
  paper.addEventListener("dblclick", (event) => {
    const slip = event.target.closest(".slip");
    if (!slip || slip.dataset.owner === "person") return;
    const text = slip.querySelector(".slip-text");
    const before = text.textContent;
    text.contentEditable = "true";
    slip.contentEditable = "false";
    text.focus();
    getSelection()?.selectAllChildren(text);
    const finish = () => {
      text.contentEditable = "false";
      const after = text.textContent.trim();
      if (after !== before && after !== "") onEdited(Number(slip.dataset.item), after);
      else text.textContent = before;
    };
    text.addEventListener("blur", finish, { once: true });
    text.addEventListener("keydown", (key) => {
      if (key.key === "Enter") {
        key.preventDefault();
        text.blur();
      }
      if (key.key === "Escape") {
        text.textContent = before;
        text.blur();
      }
    });
  });
}

/** Calls `onFocus(field, row)` when the person clicks a field; clicking the cursor's field again clears it. */
export function wireFocus(onFocus) {
  const choose = (event) => {
    if (event.target.closest(".slip-text[contenteditable='true']")) return;
    const cell = event.target.closest(".field");
    if (!cell) return;
    const already = cell.dataset.focus === "yes";
    onFocus(already ? null : cell.dataset.field, already ? 0 : Number(cell.dataset.row));
  };
  byId("paper").addEventListener("click", choose);
  byId("paper").addEventListener("keydown", (event) => {
    if ((event.key === "Enter" || event.key === " ") && event.target.classList.contains("field")) {
      event.preventDefault();
      choose(event);
    }
  });
}
