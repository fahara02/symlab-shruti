// Tula, the scorer: a port of the shruti-tula crate, kept exact by the shared vectors
// (crates/shruti-tula/tests/vectors.json). Whole numbers only; the same texts give the same
// counts and the same alignment as in Rust.

import { canonicalLiteral, rewrite } from "./numbers.js";

export { MAX_NUMBER_WORDS } from "./numbers.js";

/** The most words a text may have for score, scoreCounts and keyterms. */
export const MAX_WORDS = 20_000;
/** The most characters (after normalisation) a text may have for cer. */
export const MAX_CHARS = 20_000;
/** The most cells of the alignment table score keeps. */
export const MAX_ALIGN_CELLS = 16_777_216;

/** Lowercase, punctuation stripped, whitespace folded, digits kept. */
export const DEFAULT_SETTINGS = Object.freeze({
  lowercase: true,
  stripPunctuation: true,
  foldWhitespace: true,
  digits: "keep",
  numbers: "keep",
});

/** Nothing but the fixed steps: the text compared as written. */
export const EXACT_SETTINGS = Object.freeze({
  lowercase: false,
  stripPunctuation: false,
  foldWhitespace: false,
  digits: "keep",
  numbers: "keep",
});

/** Why texts were not scored: code "TOO_LONG" (with side, units, max) or "TOO_LONG_TO_ALIGN". */
export class TulaError extends Error {
  constructor(code, message, details) {
    super(message);
    this.name = "TulaError";
    this.code = code;
    Object.assign(this, details);
  }
}

// Rust's char::is_whitespace, exactly (JavaScript's \s differs at U+0085 and U+FEFF).
const WHITESPACE = /[\t\n\v\f\r \u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]+/u;

function isZeroWidth(code) {
  return (code >= 0x200b && code <= 0x200d) || code === 0x2060 || code === 0xfeff;
}

function isApostrophe(code) {
  return code === 0x27 || code === 0x2019 || code === 0x02bc;
}

function isMark(code) {
  return (
    (code >= 0x21 && code <= 0x2f) ||
    (code >= 0x3a && code <= 0x40) ||
    (code >= 0x5b && code <= 0x60) ||
    (code >= 0x7b && code <= 0x7e) ||
    [0xa1, 0xa7, 0xab, 0xb6, 0xb7, 0xbb, 0xbf, 0x0964, 0x0965].includes(code) ||
    (code >= 0x2010 && code <= 0x2027) ||
    (code >= 0x2030 && code <= 0x205e) ||
    (code >= 0x3001 && code <= 0x3003)
  );
}

function digit(character, code, digits) {
  if (digits === "ascii" && code >= 0x09e6 && code <= 0x09ef) return String.fromCodePoint(code - 0x09b6);
  if (digits === "bengali" && code >= 0x30 && code <= 0x39) return String.fromCodePoint(code + 0x09b6);
  return character;
}

// The Bengali letters with two canonical spellings take NFC's.
function pushCanonical(out, character) {
  switch (character) {
    case "\u09DC":
      return out + "\u09A1\u09BC";
    case "\u09DD":
      return out + "\u09A2\u09BC";
    case "\u09DF":
      return out + "\u09AF\u09BC";
    case "\u09BE":
    case "\u09D7":
      if (out.endsWith("\u09C7")) return out.slice(0, -1) + (character === "\u09BE" ? "\u09CB" : "\u09CC");
      return out + character;
    default:
      return out + character;
  }
}

function settingsOf(settings) {
  const merged = { ...DEFAULT_SETTINGS, ...(settings ?? {}) };
  if (!["keep", "ascii", "bengali"].includes(merged.digits)) {
    throw new TypeError(`digits must be "keep", "ascii" or "bengali", not ${merged.digits}`);
  }
  if (!["keep", "digits"].includes(merged.numbers)) {
    throw new TypeError(`numbers must be "keep" or "digits", not ${merged.numbers}`);
  }
  return merged;
}

// One character as the settings say, with `digits` for the digits.
function pushOne(out, original, s, digits) {
  const code = original.codePointAt(0);
  if (isZeroWidth(code)) return out;
  if (s.stripPunctuation && isApostrophe(code)) return out;
  const character = s.stripPunctuation && isMark(code) ? " " : digit(original, code, digits);
  if (!s.lowercase) return pushCanonical(out, character);
  // One character at a time, with no context, as Rust's char::to_lowercase.
  for (const lower of character.toLowerCase()) out = pushCanonical(out, lower);
  return out;
}

const isAsciiDigit = (character) => character !== undefined && character >= "0" && character <= "9";

// The end of the digit literal starting at `at` (ASCII digits, "," or "." between two of them).
function literalRun(characters, at) {
  let end = at;
  while (
    isAsciiDigit(characters[end]) ||
    (end > at && (characters[end] === "," || characters[end] === ".") && isAsciiDigit(characters[end + 1]))
  ) {
    end += 1;
  }
  return end;
}

// The normaliser's steps with every digit literal made canonical first (numbers: "digits").
function normaliseLiterals(text, s) {
  const characters = Array.from(String(text), (c) => digit(c, c.codePointAt(0), "ascii"));
  let out = "";
  let at = 0;
  while (at < characters.length) {
    const run = literalRun(characters, at);
    if (run === at) {
      out = pushOne(out, characters[at], s, "keep");
      at += 1;
      continue;
    }
    const literal = characters.slice(at, run);
    const canonical = canonicalLiteral(literal.join(""));
    if (canonical !== null) out += canonical;
    else for (const each of literal) out = pushOne(out, each, s, "keep");
    at = run;
  }
  return out;
}

/** The text as it is scored (see the crate's Normaliser and Normalisation for every step). */
export function normalise(text, settings) {
  const s = settingsOf(settings);
  let out = "";
  if (s.numbers === "digits") {
    out = normaliseLiterals(text, s);
  } else {
    for (const original of String(text)) out = pushOne(out, original, s, s.digits);
  }
  if (s.foldWhitespace) out = splitWords(out).join(" ");
  return s.numbers === "digits" ? rewrite(out) : out;
}

function splitWords(text) {
  return text.split(WHITESPACE).filter((word) => word.length > 0);
}

/** The words of the text as it is scored. */
export function words(text, settings) {
  return splitWords(normalise(text, settings));
}

const DIAGONAL = 0;
const DELETION = 1;
const INSERTION = 2;

// Levenshtein row by row; ties prefer the diagonal, then a deletion, then an insertion. The
// counts are carried forward along the choices; `choices` (when given) gets every cell's.
function sweep(reference, hypothesis, choices) {
  const width = hypothesis.length + 1;
  const subs = new Uint32Array(width);
  const dels = new Uint32Array(width);
  const ins = new Uint32Array(width);
  for (let j = 0; j < width; j++) {
    ins[j] = j;
    if (choices) choices[j] = j === 0 ? DIAGONAL : INSERTION;
  }
  for (let i = 1; i <= reference.length; i++) {
    let [ds, dd, di] = [subs[0], dels[0], ins[0]];
    dels[0] += 1;
    if (choices) choices[i * width] = DELETION;
    const unit = reference[i - 1];
    for (let j = 1; j < width; j++) {
      const [us, ud, ui] = [subs[j], dels[j], ins[j]];
      const sub = ds + (unit === hypothesis[j - 1] ? 0 : 1);
      const diagonal = sub + dd + di;
      const deletion = us + ud + ui + 1;
      const insertion = subs[j - 1] + dels[j - 1] + ins[j - 1] + 1;
      let choice;
      if (diagonal <= deletion && diagonal <= insertion) {
        [subs[j], dels[j], ins[j], choice] = [sub, dd, di, DIAGONAL];
      } else if (deletion <= insertion) {
        [dels[j], choice] = [ud + 1, DELETION];
      } else {
        [subs[j], dels[j], ins[j], choice] = [subs[j - 1], dels[j - 1], ins[j - 1] + 1, INSERTION];
      }
      if (choices) choices[i * width + j] = choice;
      [ds, dd, di] = [us, ud, ui];
    }
  }
  const last = width - 1;
  return { substitutions: subs[last], deletions: dels[last], insertions: ins[last] };
}

function within(side, units, max) {
  if (units > max) {
    throw new TulaError("TOO_LONG", `${side} has ${units} units, more than ${max}`, { side, units, max });
  }
}

function bothWords(reference, hypothesis, settings) {
  const said = words(reference, settings);
  within("reference", said.length, MAX_WORDS);
  const heard = words(hypothesis, settings);
  within("hypothesis", heard.length, MAX_WORDS);
  return [said, heard];
}

/** Errors over reference units, in thousandths, rounded half up; 0/0 is 0, n/0 is null. */
export function permille(ratio) {
  if (ratio.whole === 0) return ratio.part === 0 ? 0 : null;
  return Math.floor((ratio.part * 2000 + ratio.whole) / (2 * ratio.whole));
}

/** The ratio as a number, for display: 0/0 is 0, n/0 Infinity. */
export function ratioValue(ratio) {
  if (ratio.whole === 0) return ratio.part === 0 ? 0 : Infinity;
  return ratio.part / ratio.whole;
}

function wordScore(said, heard, counts, alignment) {
  const errors = counts.substitutions + counts.deletions + counts.insertions;
  const wer = { part: errors, whole: said.length };
  return { wordsRef: said.length, wordsHyp: heard.length, ...counts, errors, alignment, wer, werPermille: permille(wer) };
}

function trace(said, heard, choices) {
  const width = heard.length + 1;
  const path = [];
  let [row, column] = [said.length, heard.length];
  while (row > 0 || column > 0) {
    const choice = choices[row * width + column];
    if (choice === DIAGONAL) {
      const [a, b] = [said[row - 1], heard[column - 1]];
      path.push(a === b ? ["=", a] : ["~", a, b]);
    } else if (choice === DELETION) {
      path.push(["-", said[row - 1]]);
    } else {
      path.push(["+", heard[column - 1]]);
    }
    if (choice !== INSERTION) row -= 1;
    if (choice !== DELETION) column -= 1;
  }
  return path.reverse();
}

/** The word error rate with the alignment: steps ["=", w], ["~", ref, hyp], ["-", w], ["+", w]. */
export function score(reference, hypothesis, settings) {
  const [said, heard] = bothWords(reference, hypothesis, settings);
  const cells = (said.length + 1) * (heard.length + 1);
  if (cells > MAX_ALIGN_CELLS) {
    throw new TulaError("TOO_LONG_TO_ALIGN", `aligning needs ${cells} cells`, { cells });
  }
  const choices = new Uint8Array(cells);
  const counts = sweep(said, heard, choices);
  return wordScore(said, heard, counts, trace(said, heard, choices));
}

/** The counts of score without the alignment. */
export function scoreCounts(reference, hypothesis, settings) {
  const [said, heard] = bothWords(reference, hypothesis, settings);
  return wordScore(said, heard, sweep(said, heard, null), []);
}

/** The character error rate over the code points of the normalised texts (spaces count). */
export function cer(reference, hypothesis, settings) {
  const said = Array.from(normalise(reference, settings));
  within("reference", said.length, MAX_CHARS);
  const heard = Array.from(normalise(hypothesis, settings));
  within("hypothesis", heard.length, MAX_CHARS);
  const counts = sweep(said, heard, null);
  const errors = counts.substitutions + counts.deletions + counts.insertions;
  const ratio = { part: errors, whole: said.length };
  return { charsRef: said.length, charsHyp: heard.length, ...counts, errors, cer: ratio, cerPermille: permille(ratio) };
}

function occurrences(text, term) {
  let found = 0;
  let at = 0;
  while (at + term.length <= text.length) {
    if (term.every((word, k) => text[at + k] === word)) {
      found += 1;
      at += term.length;
    } else {
      at += 1;
    }
  }
  return found;
}

/** Key terms counted as word sequences after normalisation (see the crate's keyterms). */
export function keyterms(reference, hypothesis, terms, settings) {
  const [said, heard] = bothWords(reference, hypothesis, settings);
  const seen = new Set();
  const result = { expected: 0, found: 0, missed: [], falseAlarms: 0, terms: [] };
  for (const term of terms ?? []) {
    const termWords = words(term, settings);
    const key = termWords.join(" ");
    if (termWords.length === 0 || seen.has(key)) continue;
    seen.add(key);
    const count = { term, reference: occurrences(said, termWords), hypothesis: occurrences(heard, termWords) };
    result.expected += count.reference;
    result.found += Math.min(count.reference, count.hypothesis);
    result.falseAlarms += Math.max(0, count.hypothesis - count.reference);
    if (count.hypothesis < count.reference) result.missed.push(term);
    result.terms.push(count);
  }
  result.missRate = { part: result.expected - result.found, whole: result.expected };
  return result;
}

function compareRatio(left, right) {
  const settle = (r) => (r.part === 0 && r.whole === 0 ? { part: 0, whole: 1 } : r);
  const [a, b] = [settle(left), settle(right)];
  return a.part * b.whole - b.part * a.whole;
}

/** Sums many utterances (a micro-average) and keeps the worst of them. */
export class Corpus {
  constructor(keepWorst = 10) {
    this.keep = keepWorst;
    this.worst = [];
    this.totals = {
      utterances: 0, wordsRef: 0, wordsHyp: 0, substitutions: 0, deletions: 0, insertions: 0,
      charsRef: 0, charErrors: 0, keytermsExpected: 0, keytermsFound: 0, keytermFalseAlarms: 0,
    };
  }

  add(id, wordScore) {
    const t = this.totals;
    t.utterances += 1;
    t.wordsRef += wordScore.wordsRef;
    t.wordsHyp += wordScore.wordsHyp;
    t.substitutions += wordScore.substitutions;
    t.deletions += wordScore.deletions;
    t.insertions += wordScore.insertions;
    if (this.keep <= 0) return;
    this.worst.push({ id: String(id), wer: wordScore.wer });
    this.worst.sort((a, b) => compareRatio(b.wer, a.wer) || b.wer.part - a.wer.part);
    this.worst.length = Math.min(this.worst.length, this.keep);
  }

  addChars(charScore) {
    this.totals.charsRef += charScore.charsRef;
    this.totals.charErrors += charScore.errors;
  }

  addKeyterms(keytermScore) {
    this.totals.keytermsExpected += keytermScore.expected;
    this.totals.keytermsFound += keytermScore.found;
    this.totals.keytermFalseAlarms += keytermScore.falseAlarms;
  }

  wer() {
    const t = this.totals;
    return { part: t.substitutions + t.deletions + t.insertions, whole: t.wordsRef };
  }

  cer() {
    return { part: this.totals.charErrors, whole: this.totals.charsRef };
  }

  keytermMissRate() {
    return { part: this.totals.keytermsExpected - this.totals.keytermsFound, whole: this.totals.keytermsExpected };
  }
}
