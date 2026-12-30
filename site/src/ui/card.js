/**
 * The New Year card: its two lines, the words pasted on them, the line that listens next, and the person's
 * corrections. It draws what the engine's board holds; it never decides where a word goes, and never writes one.
 */

const byId = (id) => document.getElementById(id);

export function el(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attributes)) {
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else node.setAttribute(key, value);
  }
  node.append(...children);
  return node;
}

const PROMPTS = {
  name: { now: "Say your name", later: "your name" },
  wish: { now: "Now say your wish", later: "then say your wish" },
};

/** The year the card greets: the coming one in December, this one otherwise. */
export function cardYear(date = new Date()) {
  return date.getMonth() === 11 ? date.getFullYear() + 1 : date.getFullYear();
}

/** Marks the line that the next words go to. `state` is how the page stands: idle, listening, done… */
export function showActive(field) {
  byId("card").dataset.active = field ?? "";
  for (const [id, prompt] of Object.entries(PROMPTS)) {
    const hint = document.querySelector(`#${id}-body .prompt`);
    if (hint) hint.textContent = field === id ? prompt.now : prompt.later;
  }
}

/** Live words of the part being spoken, faint, on the line they will go to. */
export function showGhost(field, text) {
  for (const id of Object.keys(PROMPTS)) {
    const body = byId(`${id}-body`);
    let ghost = body.querySelector(".ghost");
    if (id !== field || !text) {
      ghost?.remove();
      continue;
    }
    if (!ghost) {
      ghost = el("span", { class: "ghost" });
      body.append(ghost);
    }
    ghost.textContent = text;
  }
}

const DOUBT_WORDS = {
  disputed: "heard two ways",
  toConfirm: "placed here to confirm",
  lowConfidence: "the model was not sure",
  provisional: "a fallback hearing",
  unvoiced: "heard where the sound seemed silent",
  changed: "changed by a spoken correction",
};

/**
 * Pastes the board's items on the card. `doubts(item)` names why the engine is unsure of an item, if it is.
 * @returns {{name: string, wish: string}} the text each line now holds, for the keepsake
 */
export function pasteItems(items, { doubts, personText }) {
  const lines = { name: [], wish: [] };
  const directions = [];
  const loose = [];
  for (const item of items) {
    if (item.place.kind === "instruction") directions.push(item.text);
    else if (item.place.kind === "field" && lines[item.place.field]) lines[item.place.field].push(item);
    else loose.push(item.text);
  }
  const text = {};
  for (const [field, list] of Object.entries(lines)) {
    const body = byId(`${field}-body`);
    const ghost = body.querySelector(".ghost");
    const words = list.map((item) => wordsOf(item, doubts(item), personText));
    if (words.length === 0) {
      const prompt = el("span", { class: "prompt" });
      body.replaceChildren(prompt, ...(ghost ? [ghost] : []));
      text[field] = "";
      continue;
    }
    // Words already on the card stay put; only new ones arrive with a little motion.
    const before = new Set([...body.querySelectorAll(".words")].map((node) => node.dataset.key));
    for (const node of words) if (!before.has(node.dataset.key)) node.classList.add("arrive");
    body.replaceChildren(...words.flatMap((node, index) => (index ? [" ", node] : [node])), ...(ghost ? [ghost] : []));
    text[field] = list.map((item) => (personText.get(item.id) ?? item.text)).join(" ");
  }
  byId("card").dataset.filled = ["name", "wish"].filter((field) => text[field]).join(" ");
  const heardAs = byId("heard-as");
  heardAs.hidden = directions.length === 0;
  heardAs.textContent = directions.length ? `Heard as directions, not written: ${directions.map((said) => `“${said}”`).join(" · ")}` : "";
  const looseLine = byId("loose");
  looseLine.hidden = loose.length === 0;
  looseLine.textContent = loose.length ? `Heard, with no line to go to: ${loose.map((said) => `“${said}”`).join(" · ")}` : "";
  return text;
}

function wordsOf(item, doubt, personText) {
  const owner = item.owner;
  const yours = owner === "person" || personText.has(item.id);
  const text = personText.has(item.id) ? personText.get(item.id) : item.text;
  const node = el("span", {
    class: "words",
    "data-item": String(item.id),
    "data-key": `${item.id}:${text}`,
    "data-owner": yours ? "person" : owner,
    text,
  });
  if (yours) node.title = "Yours: you corrected this, and the engine will not change it";
  else if (doubt) {
    node.dataset.unsure = "yes";
    node.title = `The engine is unsure of these words: ${DOUBT_WORDS[doubt] ?? doubt}. Double-click to correct.`;
  } else node.title = "Double-click to correct";
  return node;
}

/** Lets the person correct pasted words in place. `onEdited(id, text)` is called when the text changed. */
export function wireCorrections(onEdited) {
  byId("card").addEventListener("dblclick", (event) => {
    const words = event.target.closest(".words");
    if (!words || words.dataset.owner === "person") return;
    const before = words.textContent;
    words.contentEditable = "true";
    words.focus();
    getSelection()?.selectAllChildren(words);
    const finish = () => {
      words.contentEditable = "false";
      const after = words.textContent.trim();
      if (after !== before && after !== "") onEdited(Number(words.dataset.item), after);
      else words.textContent = before;
    };
    words.addEventListener("blur", finish, { once: true });
    words.addEventListener("keydown", (key) => {
      if (key.key === "Enter") {
        key.preventDefault();
        words.blur();
      }
      if (key.key === "Escape") {
        words.textContent = before;
        words.blur();
      }
    });
  });
}

/** Calls `onChoose(field)` when the person taps a line: the next words go there. */
export function wireLines(onChoose) {
  const choose = (event) => {
    if (event.target.closest(".words[contenteditable='true'], .type-in")) return;
    const line = event.target.closest(".line");
    if (line) onChoose(line.dataset.field);
  };
  byId("card").addEventListener("click", choose);
  byId("card").addEventListener("keydown", (event) => {
    if ((event.key === "Enter" || event.key === " ") && event.target.classList.contains("line")) {
      event.preventDefault();
      choose(event);
    }
  });
}

/** A few stars rise from the card when it is finished; none when the person prefers less motion. */
export function celebrate() {
  const card = byId("card");
  card.classList.remove("sealed");
  void card.offsetWidth;
  card.classList.add("sealed");
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const burst = el("span", { class: "burst", "aria-hidden": "true" });
  for (let index = 0; index < 22; index++) {
    const star = el("i");
    const angle = (Math.PI * 2 * index) / 22 + Math.random() * 0.4;
    const reach = 90 + Math.random() * 140;
    star.style.setProperty("--x", `${Math.cos(angle) * reach}px`);
    star.style.setProperty("--y", `${Math.sin(angle) * reach * 0.7 - 40}px`);
    star.style.setProperty("--d", `${Math.random() * 180}ms`);
    star.style.setProperty("--s", `${0.6 + Math.random() * 0.9}`);
    burst.append(star);
  }
  card.append(burst);
  setTimeout(() => burst.remove(), 2200);
}

/** Clears the card for a new one. */
export function clearCard() {
  const card = byId("card");
  card.classList.remove("sealed");
  pasteItems([], { doubts: () => undefined, personText: new Map() });
  showGhost(null, "");
}
