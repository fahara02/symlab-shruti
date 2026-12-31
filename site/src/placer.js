/**
 * The card's placer, written for this page. It reads the heard words in spoken order and proposes where they go, as
 * spans of heard words only: it never writes a word. The engine checks every proposal as a whole and refuses one that
 * drops a word, doubles one, or cuts a "no" from the word it negates.
 *
 * The rules, for each part (a stretch of speech between pauses):
 * 1. A part starts in the field the page gave it when it was cut: the name while the name is empty, then the wish.
 * 2. "My name is", "my wish is", "wish" and the like move to that field. They are heard and shown, not written.
 * 3. "I wish", "I hope" and the like move to the wish and stay in it: they belong to the wish.
 * 4. At the start of a part that goes to the name, a greeting ("hi, I'm") is heard and shown, not written.
 * 5. A part that goes to the name but holds more words than a name has, and no "my name is", is a wish said first:
 *    all of it goes to the wish, and the name waits for the next part.
 * Every word lands somewhere: in a field, or among the words heard as instructions.
 */
import { card } from "./layouts.js";

/** Lower case, without the punctuation around it: how the engine compares words. */
export const normalForm = (word) =>
  word
    .replace(/^[^\p{L}\p{N}']+|[^\p{L}\p{N}']+$/gu, "")
    .replace(/’/g, "'")
    .toLowerCase();

const phrases = (list) => list.map((said) => said.split(" ")).sort((a, b) => b.length - a.length);

function phrasesOf(form) {
  const commands = [];
  for (const field of form.fields) for (const words of phrases(field.commands)) commands.push({ field: field.id, words });
  commands.sort((a, b) => b.words.length - a.words.length);
  const openings = [];
  for (const field of form.fields) for (const words of phrases(field.openings ?? [])) openings.push({ field: field.id, words });
  const greetings = phrases(form.fields.find((field) => field.id === "name")?.greetings ?? []);
  return { commands, openings, greetings };
}

const matchAt = (words, at, phrase) => phrase.every((part, offset) => words[at + offset]?.normal === part);

/** Routes the words of one part, starting in `start`. */
function routePart(words, start, said, { greet }) {
  const routed = [];
  let current = start;
  let at = 0;
  let named = false;
  if (greet && start === "name") {
    const greeting = said.greetings.find((phrase) => matchAt(words, 0, phrase));
    if (greeting) {
      for (const word of words.slice(0, greeting.length)) routed.push({ word, place: { kind: "instruction" } });
      at = greeting.length;
    }
  }
  while (at < words.length) {
    const command = said.commands.find((phrase) => matchAt(words, at, phrase.words));
    if (command) {
      for (const word of words.slice(at, at + command.words.length)) routed.push({ word, place: { kind: "instruction" } });
      current = command.field;
      named ||= command.field === "name";
      at += command.words.length;
      continue;
    }
    const opening = said.openings.find((phrase) => matchAt(words, at, phrase.words));
    if (opening) {
      current = opening.field;
      for (const word of words.slice(at, at + opening.words.length)) routed.push({ word, place: field(current) });
      at += opening.words.length;
      continue;
    }
    routed.push({ word: words[at], place: field(current) });
    at += 1;
  }
  return { routed, named, end: current };
}

const field = (id) => ({ kind: "field", field: id, row: 0 });

/** One part's words, with rule 5. */
function placePart(words, start, said, form) {
  const first = routePart(words, start, said, { greet: true });
  const nameWords = first.routed.filter(({ place }) => place.field === "name").length;
  if (start === "name" && !first.named && nameWords > form.nameWordsMax) {
    return routePart(words, "wish", said, { greet: false });
  }
  return first;
}

const samePlace = (a, b) => a.kind === b.kind && a.field === b.field && a.row === b.row;
const placeKey = (place) => (place.kind === "field" ? `${place.field}:${place.row}` : place.kind);
const sourceKey = (source) => JSON.stringify(source);

/** Routed words to proposed items: neighbours going to one place become one item, runs of one source one span. */
function assemble(routed, engineItems) {
  const items = [];
  for (const { word, place } of routed) {
    const last = items.at(-1);
    if (!last || !samePlace(last.place, place)) items.push({ keep: null, place, certainty: "certain", spans: [] });
    const item = items.at(-1);
    const span = item.spans.at(-1);
    if (span && sourceKey(span.source) === sourceKey(word.source) && span.words.end === word.index) span.words.end += 1;
    else item.spans.push({ source: word.source, words: { start: word.index, end: word.index + 1 } });
  }
  const keepable = new Map();
  for (const item of engineItems) {
    const first = item.spans[0];
    if (first) keepable.set(`${placeKey(item.place)}|${sourceKey(first.source)}:${first.words.start}`, item.id);
  }
  for (const item of items) {
    const first = item.spans[0];
    const key = `${placeKey(item.place)}|${sourceKey(first.source)}:${first.words.start}`;
    if (keepable.has(key)) {
      item.keep = keepable.get(key);
      keepable.delete(key);
    }
  }
  return items;
}

/**
 * A proposal for the whole board as it stands.
 * @param {{words: {source, index, text, persons: boolean}[], items: {id, owner, place, spans}[]}} board
 *        `words` in spoken order; `persons` marks words the person holds, which a placer must leave alone.
 * @param {Map<number, string>} assigned the field each part started in, as the page chose it when the part was cut
 * @param {object} [form] the card
 * @returns {{items: object[]}}
 */
export function propose(board, assigned, form = card) {
  const said = phrasesOf(form);
  const words = board.words
    .filter((word) => !word.persons)
    .map((word) => ({ ...word, normal: normalForm(word.text) }));
  const routed = [];
  let previous;
  for (let at = 0; at < words.length; ) {
    const key = sourceKey(words[at].source);
    let end = at;
    while (end < words.length && sourceKey(words[end].source) === key) end += 1;
    const source = words[at].source;
    // A part starts where the page put it; words the person added later follow the field before them.
    const start = (source.kind === "part" ? assigned.get(source.part) : undefined) ?? previous ?? form.fields[0].id;
    const part = placePart(words.slice(at, end), start, said, form);
    routed.push(...part.routed);
    previous = part.end;
    at = end;
  }
  const engineItems = board.items.filter((item) => item.owner === "engine");
  return { items: assemble(routed, engineItems) };
}

/** Where the next part goes when nothing is chosen: the name while it holds nothing, then the wish. */
export function nextField(board, pending) {
  const holds = (id) => board.items.some((item) => item.place.kind === "field" && item.place.field === id && item.text.trim());
  if (holds("name") || pending.has("name")) return "wish";
  return "name";
}
