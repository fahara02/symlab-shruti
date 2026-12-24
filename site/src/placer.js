/**
 * A small rule placer, written for this page while shruti-place's rules are not yet in WebAssembly. It reads the
 * heard words in spoken order and proposes where they go, as spans of heard words only: it never writes a word.
 * The engine checks every proposal as a whole and refuses what breaks a rule, such as a "no" cut from its word.
 *
 * Rules, in order:
 * 1. A cursor set to "only here" takes everything.
 * 2. A field's heading, said anywhere, makes that field the current one. The heading's own words are not placed:
 *    a heading is a command. A heading that starts a row ("item") opens the next row once the row has words.
 * 3. While a field is current, words go there.
 * 4. Before any heading, a sentence (up to a full stop, or a pause between parts) goes to the field whose terms it holds most often (ties: first on the page).
 * 5. Otherwise it goes to the cursor's field, to be confirmed; with no cursor it is not placed.
 *
 * In a field that asks for it, the placer also names the engine's rules of form for runs of number words and for
 * unit words. It names a rule and a span; the engine writes the digits, and keeps the words heard behind them.
 */
import { english, leafFields } from "./layouts.js";

const NUMBER_WORDS = new Set(english.numberWords.map((entry) => entry.word));
const JOINERS = new Set(english.numberJoiners);
const UNIT_WORDS = new Set(english.units.map((entry) => entry.word));

/** Lower case, without the punctuation around it: how the engine compares words. */
export const normalForm = (word) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "").toLowerCase();

const endsSentence = (word) => /[.?!;:]$/.test(word);

/** Every heading of every field, longest first, as lists of normal words. */
function headingsOf(layout) {
  const headings = [];
  for (const field of leafFields(layout)) {
    for (const said of [field.heading, ...field.names]) headings.push({ field, words: said.split(" ") });
  }
  return headings.sort((a, b) => b.words.length - a.words.length);
}

function headingAt(words, at, headings) {
  return headings.find(({ words: heading }) =>
    heading.every((part, offset) => words[at + offset]?.normal === part),
  );
}

/** The field whose terms the words hold most often. */
function byTerms(words, fields) {
  let best;
  for (const field of fields) {
    const hits = words.filter((word) => field.terms.includes(word.normal)).length;
    if (hits > 0 && (!best || hits > best.hits)) best = { field, hits };
  }
  return best?.field;
}

/** Where words go, given the current field and the rows of each group. */
function placeOf(field, rows) {
  if (!field) return { kind: "notPlaced" };
  return { kind: "field", field: field.id, row: field.group ? rows.get(field.group.id) ?? 1 : 0 };
}

/** A sentence of words with no heading before it: by terms, then by the cursor. */
function looseSentence(sentence, context) {
  const field = byTerms(sentence, context.fields);
  if (field) return { place: placeOf(field, context.rows), certainty: "certain" };
  const cursor = context.fields.find((candidate) => candidate.id === context.focus.field);
  if (cursor) return { place: placeOf(cursor, context.rows), certainty: "toConfirm" };
  return { place: { kind: "notPlaced" }, certainty: "toConfirm" };
}

/** Opens the next row of a group when the heading starts rows and the current row already has words. */
function openRow(field, context) {
  if (!field.group) return;
  const group = field.group.id;
  const row = context.rows.get(group) ?? 1;
  if (field.startsRow && context.filled.has(`${group}:${row}`)) {
    context.rows.set(group, Math.min(row + 1, field.group.rows ?? row + 1));
  } else if (!context.rows.has(group)) {
    context.rows.set(group, row);
  }
}

function routeWords(words, context) {
  const routed = [];
  let current;
  let loose = [];
  const flushLoose = () => {
    if (loose.length === 0) return;
    const { place, certainty } = looseSentence(loose, context);
    for (const word of loose) routed.push({ word, place, certainty });
    loose = [];
  };
  for (let at = 0; at < words.length; ) {
    const heading = headingAt(words, at, context.headings);
    if (heading) {
      flushLoose();
      current = heading.field;
      openRow(current, context);
      for (const word of words.slice(at, at + heading.words.length)) {
        routed.push({ word, place: { kind: "instruction" }, certainty: "certain" });
      }
      at += heading.words.length;
      continue;
    }
    const word = words[at];
    if (current) {
      const place = placeOf(current, context.rows);
      if (current.group) context.filled.add(`${current.group.id}:${place.row}`);
      routed.push({ word, place, certainty: "certain" });
    } else {
      loose.push(word);
      if (word.endsSentence) flushLoose();
    }
    at += 1;
  }
  flushLoose();
  return routed;
}

const samePlace = (a, b) => a.kind === b.kind && a.field === b.field && a.row === b.row;
const placeKey = (place) => (place.kind === "field" ? `${place.field}:${place.row}` : place.kind);
const sourceKey = (source) => JSON.stringify(source);

/** Routed words to proposed items: neighbours going to one place become one item, runs of one source one span. */
function assemble(routed, engineItems) {
  const items = [];
  for (const { word, place, certainty } of routed) {
    const last = items.at(-1);
    if (!last || !samePlace(last.place, place) || last.certainty !== certainty) {
      items.push({ keep: null, place, certainty, spans: [] });
    }
    const item = items.at(-1);
    const span = item.spans.at(-1);
    if (span && sourceKey(span.source) === sourceKey(word.source) && span.words.end === word.index) {
      span.words.end += 1;
    } else {
      item.spans.push({ source: word.source, words: { start: word.index, end: word.index + 1 } });
    }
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

/** Runs of number words (joined by "and") and single unit words inside one span, as rules for the engine. */
function formsOf(items, normals, fields) {
  const forms = [];
  const asks = new Set(fields.filter((field) => field.forms).map((field) => field.id));
  items.forEach((item, position) => {
    if (item.place.kind !== "field" || !asks.has(item.place.field)) return;
    for (const span of item.spans) {
      const key = (index) => `${sourceKey(span.source)}#${index}`;
      let run;
      const close = () => {
        while (run && JOINERS.has(normals.get(key(run.end - 1)))) run.end -= 1;
        if (run) forms.push({ item: position, rule: "number", span: { source: span.source, words: { ...run } } });
        run = undefined;
      };
      for (let index = span.words.start; index < span.words.end; index++) {
        const normal = normals.get(key(index));
        if (NUMBER_WORDS.has(normal)) {
          run ??= { start: index, end: index };
          run.end = index + 1;
        } else if (run && JOINERS.has(normal)) {
          run.end = index + 1;
        } else {
          close();
          if (UNIT_WORDS.has(normal)) {
            forms.push({ item: position, rule: "unit", span: { source: span.source, words: { start: index, end: index + 1 } } });
          }
        }
      }
      close();
    }
  });
  return forms;
}

/**
 * A proposal for the whole board as it stands.
 * @param {{words: {source, index, text, persons: boolean}[], items: {id, owner, place, spans}[]}} board
 *        `words` in spoken order; `persons` marks words the person holds, which a placer must leave alone.
 * @param {{field: string|null, row: number, only: boolean}} focus
 * @param {object} layout one of `layouts`
 */
export function propose(board, focus, layout) {
  const words = board.words
    .filter((word) => !word.persons)
    .map((word) => ({ ...word, normal: normalForm(word.text), endsSentence: endsSentence(word.text) }))
    .filter((word) => word.normal !== "" || word.text !== "");
  // A pause ends a sentence too: the last word of each part does, whatever its punctuation.
  words.forEach((word, at) => {
    const next = words[at + 1];
    if (!next || sourceKey(next.source) !== sourceKey(word.source)) word.endsSentence = true;
  });
  const fields = leafFields(layout);
  const context = { fields, headings: headingsOf(layout), focus, rows: new Map(), filled: new Set() };
  const focused = fields.find((field) => field.id === focus.field);
  if (focused?.group) context.rows.set(focused.group.id, Math.max(1, focus.row));
  const engineItems = board.items.filter((item) => item.owner === "engine");
  const normals = new Map(words.map((word) => [`${sourceKey(word.source)}#${word.index}`, word.normal]));
  const routed =
    focus.only && focused
      ? words.map((word) => ({ word, place: placeOf(focused, context.rows), certainty: "certain" }))
      : routeWords(words, context);
  const items = assemble(routed, engineItems);
  return { items, forms: formsOf(items, normals, fields) };
}
