// Nighantu, the term matcher: a port of the shruti-nighantu crate, kept exact by the shared
// vectors (crates/shruti-nighantu/tests/vectors.json). Whole numbers only; the same lexicon and
// text give the same proposals as in Rust, whatever order the terms were given in.

/** The most terms a lexicon may hold. */
export const MAX_TERMS = 50_000;
/** The most aliases a term may have. */
export const MAX_ALIASES = 16;
/** The most words a spelling may have after folding. */
export const MAX_TERM_WORDS = 6;
/** The most characters a spelling or an id may have, as given. */
export const MAX_TERM_CHARS = 100;
/** The most words a text may have for find. */
export const MAX_TEXT_WORDS = 10_000;

/** The default settings of find. */
export const DEFAULT_SETTINGS = Object.freeze({
  minScorePermille: 600,
  maxProposals: 32,
  maxOthers: 3,
  layers: Object.freeze({ exact: true, folded: true, edit: true, phonetic: true, transliterated: true }),
  priorBandPermille: 0,
});

/** Why a lexicon was not built or a text not read; `code` names the reason. */
export class NighantuError extends Error {
  constructor(code, message, details) {
    super(message);
    this.name = "NighantuError";
    this.code = code;
    Object.assign(this, details);
  }
}

// ---- The forms of words (as shruti-tula's normaliser, then the Latin folds) ----

// Rust's char::is_whitespace, exactly.
const WHITESPACE = /^[\t\n\v\f\r \u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]$/u;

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

function isSeparator(character) {
  if (WHITESPACE.test(character)) return true;
  const code = character.codePointAt(0);
  return !isZeroWidth(code) && !isApostrophe(code) && isMark(code);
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

const LATIN_FOLDS = [
  ["àáâãäåāăą", "a"], ["çćĉċč", "c"], ["ďđ", "d"], ["èéêëēĕėęě", "e"], ["ĝğġģ", "g"], ["ĥħ", "h"],
  ["ìíîïĩīĭįı", "i"], ["ĵ", "j"], ["ķ", "k"], ["ĺļľŀł", "l"], ["ñńņňŉ", "n"], ["òóôõöøōŏő", "o"],
  ["ŕŗř", "r"], ["śŝşš", "s"], ["ţťŧ", "t"], ["ùúûüũūŭůűų", "u"], ["ŵ", "w"], ["ýÿŷ", "y"],
  ["źżž", "z"], ["ß", "ss"], ["æ", "ae"], ["œ", "oe"], ["þ", "th"], ["ð", "d"], ["ǎ", "a"],
  ["ǐ", "i"], ["ǒ", "o"], ["ǔ", "u"],
];

// The written form: zero-width characters dropped, Bengali spellings folded.
function written(piece) {
  let out = "";
  for (const character of piece) {
    if (!isZeroWidth(character.codePointAt(0))) out = pushCanonical(out, character);
  }
  return out;
}

// The folded form of a piece with no separators in it.
function fold(piece) {
  let normal = "";
  for (const original of piece) {
    const code = original.codePointAt(0);
    if (isZeroWidth(code) || isApostrophe(code)) continue;
    const character = code >= 0x09e6 && code <= 0x09ef ? String.fromCodePoint(code - 0x09b6) : original;
    for (const lower of character.toLowerCase()) normal = pushCanonical(normal, lower);
  }
  let out = "";
  for (const character of normal) {
    const code = character.codePointAt(0);
    if (code >= 0x0300 && code <= 0x036f) continue;
    const plain = LATIN_FOLDS.find(([from]) => from.includes(character));
    out += plain ? plain[1] : character;
  }
  return out;
}

// ---- Numbers, patterns and units ----

/** The units known without being given (the crate's DEFAULT_UNITS). */
export const DEFAULT_UNITS = Object.freeze([
  "mg", "g", "kg", "mcg", "µg", "ml", "l", "cl", "dl", "mm", "cm", "m", "km", "ft", "kw", "w",
  "v", "mah", "hz", "khz", "mhz", "rpm", "psi", "bar", "kpa", "°c", "%", "pc", "pcs", "x",
  "মি.গ্রা.", "মি.গ্রা", "মিগ্রা", "গ্রাম", "গ্রা.", "গ্রা", "কেজি", "মি.লি.", "মি.লি", "মিলি",
  "লিটার", "সেমি", "মিমি", "মিটার", "কিমি", "ভোল্ট", "ঘণ্টা", "টি", "টা", "পিস", "সে.মি.",
  "কি.মি.",
]);
/** The most units a lexicon may be given besides the defaults. */
export const MAX_UNITS = 64;
/** The most characters a unit may have. */
export const MAX_UNIT_CHARS = 16;

const PLAIN = "plain";
const FIXED_MARK = "\u001F";

const lowerChars = (text) => [...text].flatMap((c) => [...c.toLowerCase()]);
const isDigit = (c) => c !== undefined && ((c >= "0" && c <= "9") || (c >= "\u09E6" && c <= "\u09EF"));
const isBoundary = (chars, at) => at >= chars.length || isSeparator(chars[at]);

function measures(extra) {
  if (extra.length > MAX_UNITS) {
    throw new NighantuError("TOO_MANY_UNITS", `${extra.length} units, more than ${MAX_UNITS}`, { units: extra.length });
  }
  for (const unit of extra) {
    const chars = [...unit];
    const good = chars.length > 0 && chars.length <= MAX_UNIT_CHARS && !isDigit(chars[0]) && !chars.some((c) => WHITESPACE.test(c));
    if (!good) {
      const shown = chars.slice(0, MAX_UNIT_CHARS).join("");
      throw new NighantuError("BAD_UNIT", `${shown} cannot be a unit`, { unit: shown });
    }
  }
  const list = [...DEFAULT_UNITS, ...extra].map(lowerChars);
  list.sort((a, b) => b.length - a.length || compareText(a.join(""), b.join("")));
  return list.filter((unit, i) => i === 0 || unit.join("") !== list[i - 1].join(""));
}

function unitAt(chars, at, list) {
  for (const unit of list) {
    const lowered = [];
    let end = at;
    while (lowered.length < unit.length && end < chars.length) {
      lowered.push(...chars[end].toLowerCase());
      end += 1;
    }
    if (lowered.length === unit.length && lowered.every((c, i) => c === unit[i]) && isBoundary(chars, end)) return end;
  }
  return null;
}

function digitsEnd(chars, at) {
  let end = at;
  while (isDigit(chars[end])) end += 1;
  return end;
}

const joins = (chars, at, marks) => marks.includes(chars[at]) && isDigit(chars[at + 1]);

function numberAt(chars, at, list) {
  let end = digitsEnd(chars, at);
  if (end === at) return null;
  let piece = "number";
  if (joins(chars, end, "+")) {
    piece = "pattern";
    while (joins(chars, end, "+")) end = digitsEnd(chars, end + 1);
  } else if (joins(chars, end, ".,")) {
    end = digitsEnd(chars, end + 1);
  }
  return isBoundary(chars, end) || unitAt(chars, end, list) !== null ? [end, piece] : null;
}

function foldFixed(text) {
  return [...text]
    .map((c) => (c >= "\u09E6" && c <= "\u09EF" ? String.fromCodePoint(c.codePointAt(0) - 0x09b6) : c))
    .flatMap((c) => [...c.toLowerCase()])
    .join("");
}

// The words of a text with their places in characters (code points): numbers, patterns and the
// units right after a number first, then plain words between separators.
function words(text, list) {
  const chars = [...String(text)];
  const found = [];
  const push = (start, end, piece) => {
    const raw = chars.slice(start, end).join("");
    const w = written(raw);
    const folded = piece === PLAIN ? fold(raw) : foldFixed(w);
    if (folded.length > 0) found.push({ start, end, written: w, folded, piece });
  };
  let at = 0;
  while (at < chars.length) {
    if (isSeparator(chars[at])) {
      at += 1;
      continue;
    }
    const number = numberAt(chars, at, list);
    if (number) {
      const [end, piece] = number;
      push(at, end, piece);
      let next = end;
      while (next < chars.length && WHITESPACE.test(chars[next])) next += 1;
      const unitEnd = unitAt(chars, next, list);
      if (unitEnd !== null) push(next, unitEnd, "unit");
      at = unitEnd ?? end;
      continue;
    }
    let end = at;
    while (end < chars.length && !isSeparator(chars[end])) end += 1;
    push(at, end, PLAIN);
    at = end;
  }
  return found;
}

function isBengaliMark(code) {
  return (
    (code >= 0x0981 && code <= 0x0983) ||
    code === 0x09bc ||
    (code >= 0x09be && code <= 0x09cd) ||
    code === 0x09d7 ||
    (code >= 0x09e2 && code <= 0x09e3)
  );
}

function hasBengali(text) {
  for (const character of text) {
    const code = character.codePointAt(0);
    if (code >= 0x0980 && code <= 0x09ff) return true;
  }
  return false;
}

// A unit: a character and up to two combining marks after it, as a string.
function units(folded) {
  const found = [];
  let marks = 0;
  for (const character of folded) {
    if (isBengaliMark(character.codePointAt(0)) && found.length > 0) {
      marks += 1;
      if (marks <= 2) found[found.length - 1] += character;
      continue;
    }
    found.push(character);
    marks = 0;
  }
  return found;
}

// The 64-bit sketch of the units, as two 32-bit halves.
function signature(list) {
  let low = 0;
  let high = 0;
  for (const unit of list) {
    const codes = [...unit].map((c) => c.codePointAt(0));
    const rotate = (x, by) => ((x << by) | (x >>> (32 - by))) >>> 0;
    const hash = ((codes[0] ?? 0) ^ rotate(codes[1] ?? 0, 7) ^ rotate(codes[2] ?? 0, 14)) & 63;
    if (hash < 32) low = (low | (1 << hash)) >>> 0;
    else high = (high | (1 << (hash - 32))) >>> 0;
  }
  return [low, high];
}

function bits(value) {
  let count = 0;
  let rest = value >>> 0;
  while (rest !== 0) {
    rest &= rest - 1;
    count += 1;
  }
  return count;
}

function forms(run) {
  let folded = "";
  let plain = "";
  const fixed = [];
  for (const w of run) {
    if (w.piece === PLAIN) {
      folded += w.folded;
      plain += w.folded;
    } else {
      folded += FIXED_MARK + w.folded + FIXED_MARK;
      fixed.push(w.folded);
    }
  }
  const list = units(plain);
  return {
    written: run.map((w) => w.written).join(" "),
    folded,
    fixed: fixed.join(FIXED_MARK),
    units: list,
    signature: signature(list),
    key: soundKey(plain),
    latin: transliterate(plain),
    bengali: hasBengali(plain),
  };
}

// ---- The Bengali to Latin table and the sound key ----

const NUKTA = "\u09BC";
const VIRAMA = "\u09CD";

const BENGALI = new Map(
  Object.entries({
    "অআা": "a", "ইঈিী": "i", "উঊুূ": "u", "ঋৃ": "ri", "এে": "e", "ঐৈ": "oi", "ওো": "o", "ঔৌ": "ou",
    "ক": "k", "খ": "kh", "গ": "g", "ঘ": "gh", "ঙং": "ng", "চ": "ch", "ছ": "chh", "জয": "j", "ঝ": "jh",
    "ঞণন": "n", "টতৎ": "t", "ঠথ": "th", "ডদ": "d", "ঢধ": "dh", "প": "p", "ফ": "ph", "ব": "b",
    "ভ": "bh", "ম": "m", "র": "r", "ল": "l", "শষ": "sh", "স": "s", "হঃ": "h", "ঁ্\u09D7": "",
  }).flatMap(([letters, latin]) => [...letters].map((letter) => [letter, latin])),
);

const WITH_NUKTA = new Map([["ড", "r"], ["ঢ", "rh"], ["য", "y"]]);

/** A Latin spelling of a text: each Bengali letter and sign by the crate's table. */
export function transliterate(text) {
  const letters = [...String(text)];
  let out = "";
  let previous = "";
  for (let at = 0; at < letters.length; at += 1) {
    const character = letters[at];
    const nukta = letters[at + 1] === NUKTA;
    if (nukta) at += 1;
    let latin;
    if (nukta) latin = WITH_NUKTA.get(character) ?? BENGALI.get(character);
    else if (character === "য" && previous === VIRAMA) latin = "y";
    else latin = BENGALI.get(character);
    if (latin !== undefined) out += latin;
    else if (character !== NUKTA) out += character;
    previous = character;
  }
  return out;
}

const isVowel = (c) => "aeiouy".includes(c) && c !== "";

function consonant(current, next) {
  const pair = current + next;
  const pairs = { ph: "F", sh: "S", ch: "C", ck: "K", ng: "N" };
  if (next !== "" && pairs[pair]) return [pairs[pair], 2];
  if (current === "c") return ["eiy".includes(next) && next !== "" ? "S" : "K", 1];
  const single = { q: "K", x: "KS", z: "J", v: "B" };
  if (single[current]) return [single[current], 1];
  return ["bdfghjklmnprstw".includes(current) ? current.toUpperCase() : "", 1];
}

function soundAt(letters, at) {
  const current = letters[at];
  const next = letters[at + 1] ?? "";
  if (current >= "0" && current <= "9") return [current, 1];
  if (isVowel(current)) return [at === 0 ? "A" : "", 1];
  if (current === "w" || current === "h") return [at === 0 && isVowel(next) ? current.toUpperCase() : "", 1];
  const [sound, used] = consonant(current, next);
  return [sound, letters[at + used] === "h" ? used + 1 : used];
}

/** The sound key of a text: transliterated, then reduced to a consonant skeleton. */
export function soundKey(text) {
  const letters = [...transliterate(text)]
    .map((c) => (c >= "A" && c <= "Z" ? c.toLowerCase() : c))
    .filter((c) => (c >= "a" && c <= "z") || (c >= "0" && c <= "9"));
  let key = "";
  let at = 0;
  while (at < letters.length) {
    const [sound, used] = soundAt(letters, at);
    for (const character of sound) if (!key.endsWith(character)) key += character;
    at += Math.max(used, 1);
  }
  return key;
}

// ---- The distance ----

// The optimal string alignment distance when at most `limit`, else null; banded as in Rust.
function within(left, right, limit) {
  if (Math.abs(left.length - right.length) > limit) return null;
  const cap = limit + 1;
  const width = right.length + 1;
  let before = new Array(width).fill(cap);
  let last = Array.from({ length: width }, (_, j) => Math.min(j, cap));
  let row = new Array(width).fill(cap);
  for (let i = 1; i <= left.length; i += 1) {
    row.fill(cap);
    row[0] = Math.min(i, cap);
    const high = Math.min(i + limit, right.length);
    for (let j = Math.max(i - limit, 1); j <= high; j += 1) {
      const same = left[i - 1] === right[j - 1];
      let best = Math.min(last[j - 1] + (same ? 0 : 1), last[j] + 1, row[j - 1] + 1);
      if (i > 1 && j > 1 && !same && left[i - 1] === right[j - 2] && left[i - 2] === right[j - 1]) {
        best = Math.min(best, before[j - 2] + 1);
      }
      row[j] = Math.min(best, cap);
    }
    if (row.every((value) => value > limit)) return null;
    [before, last, row] = [last, row, before];
  }
  return last[right.length] <= limit ? last[right.length] : null;
}

// ---- The lexicon ----

const KINDS = ["exact", "folded", "edit", "phonetic", "transliterated"];

// Rust's String order: by code point (UTF-8 bytes), not by UTF-16 unit.
function compareText(left, right) {
  const a = [...left];
  const b = [...right];
  for (let i = 0; i < Math.min(a.length, b.length); i += 1) {
    const difference = a[i].codePointAt(0) - b[i].codePointAt(0);
    if (difference !== 0) return difference;
  }
  return a.length - b.length;
}

const count = (text) => [...text].length;

function threshold(length) {
  if (length <= 3) return 0;
  return length <= 6 ? 1 : 2;
}

const nearScore = (edits, length) => 900 - Math.floor((edits * 1000) / length);
const soundScore = (key) => 450 + 50 * Math.min(count(key), 6);

function checkTerm(term) {
  const chars = count(term.id);
  if (chars > MAX_TERM_CHARS) {
    const id = [...term.id].slice(0, MAX_TERM_CHARS).join("");
    throw new NighantuError("TOO_LONG", `term ${id} has a spelling of ${chars} characters`, { id, chars });
  }
  if (term.aliases.length > MAX_ALIASES) {
    const aliases = term.aliases.length;
    throw new NighantuError("TOO_MANY_ALIASES", `term ${term.id} has ${aliases} aliases`, { id: term.id, aliases });
  }
}

function entry(place, term, spelling, list) {
  const id = term.id;
  const chars = count(spelling);
  if (chars > MAX_TERM_CHARS) throw new NighantuError("TOO_LONG", `term ${id}: ${chars} characters`, { id, chars });
  const run = words(spelling, list);
  if (run.length === 0) throw new NighantuError("EMPTY_SPELLING", `term ${id} has a spelling with no words`, { id });
  if (run.length > MAX_TERM_WORDS) {
    throw new NighantuError("TOO_MANY_WORDS", `term ${id}: ${run.length} words`, { id, words: run.length });
  }
  return { term: place, spelling, words: run.length, forms: forms(run) };
}

function termOf(term) {
  const prior = term?.prior ?? 0;
  if (!Number.isInteger(prior) || prior < 0 || prior > 0xffffffff) {
    throw new TypeError(`prior must be a whole number from 0 to 4294967295, not ${prior}`);
  }
  return {
    id: String(term?.id ?? ""),
    text: String(term?.text ?? ""),
    aliases: (term?.aliases ?? []).map(String),
    prior,
  };
}

function add(map, key, place) {
  const list = map.get(key);
  if (list) list.push(place);
  else map.set(key, [place]);
}

/** A checked list of terms and its index. Built once, read by any number of finds. */
export class Lexicon {
  constructor(terms, options) {
    this._measures = measures([...(options?.units ?? [])].map(String));
    const given = [...(terms ?? [])].map(termOf);
    if (given.length > MAX_TERMS) {
      throw new NighantuError("TOO_MANY_TERMS", `${given.length} terms, more than ${MAX_TERMS}`, { terms: given.length });
    }
    const index = given.findIndex((term) => term.id === "");
    if (index >= 0) throw new NighantuError("EMPTY_ID", `term ${index} has no id`, { index });
    const sorted = given.sort((a, b) => compareText(a.id, b.id));
    for (let i = 1; i < sorted.length; i += 1) {
      const id = sorted[i].id;
      if (id === sorted[i - 1].id) throw new NighantuError("DUPLICATE_ID", `two terms have id ${id}`, { id });
    }
    const entries = [];
    sorted.forEach((term, place) => {
      checkTerm(term);
      for (const spelling of [term.text, ...term.aliases]) entries.push(entry(place, term, spelling, this._measures));
    });
    this._terms = sorted;
    this._index(entries);
  }

  _index(entries) {
    this._entries = entries;
    this._written = new Map();
    this._folded = new Map();
    this._sounds = new Map();
    const sizes = new Set();
    entries.forEach((e, place) => {
      add(this._written, e.forms.written, place);
      add(this._folded, e.forms.folded, place);
      if (e.forms.key.length >= 2 && e.forms.units.length >= 3) add(this._sounds, e.forms.key, place);
      for (let size = Math.max(e.words - 1, 1); size <= e.words + 1; size += 1) sizes.add(size);
    });
    this._sizes = [...sizes].sort((a, b) => a - b);
    const byLength = entries
      .map((e, place) => [e.forms.units.length, place])
      .filter(([length]) => length >= 4)
      .sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    this._lengths = byLength.map(([length]) => length);
    this._byLength = byLength.map(([, place]) => place);
  }

  /** The terms, sorted by id. */
  get terms() {
    return this._terms.map((t) => ({ id: t.id, text: t.text, aliases: [...t.aliases], prior: t.prior }));
  }

  /** The proposals for a text, in the order of the text. */
  find(text, settings) {
    const s = settingsOf(settings);
    const list = words(text, this._measures);
    if (list.length > MAX_TEXT_WORDS) {
      throw new NighantuError("TEXT_TOO_LONG", `the text has ${list.length} words`, { words: list.length });
    }
    const hits = [];
    for (let first = 0; first < list.length; first += 1) {
      for (const size of this._sizes) {
        if (first + size > list.length) break;
        const window = { first, size, forms: forms(list.slice(first, first + size)) };
        this._compare(window, s, hits);
      }
    }
    return choose(this, s, hits, [text, list]);
  }

  _compare(window, s, hits) {
    const hit = (place, score, kind, distance) => {
      const term = this._entries[place].term;
      const prior = this._terms[term].prior;
      hits.push({ first: window.first, size: window.size, term, prior, entry: place, score, kind, distance });
    };
    const listed = (places, exact) =>
      (places ?? []).filter((place) => {
        const w = this._entries[place].words;
        return exact ? w === window.size : Math.abs(w - window.size) <= 1;
      });
    if (s.layers.exact) for (const p of listed(this._written.get(window.forms.written), true)) hit(p, 1000, 0, 0);
    if (s.layers.folded) for (const p of listed(this._folded.get(window.forms.folded), false)) hit(p, 950, 1, 0);
    if (s.layers.phonetic || s.layers.transliterated) {
      for (const p of listed(this._sounds.get(window.forms.key), false)) {
        const scored = soundMatch(this._entries[p], window, s);
        if (scored) hit(p, scored[0], scored[1], 0);
      }
    }
    if (s.layers.edit) this._edit(window, hit);
  }

  _edit(window, hit) {
    const length = window.forms.units.length;
    if (length === 0 || length > MAX_TERM_CHARS + 2) return;
    const low = partition(this._lengths, (other) => other < Math.max(length - 2, 0));
    const high = partition(this._lengths, (other) => other <= length + 2);
    for (const place of this._byLength.slice(low, high)) {
      const e = this._entries[place];
      const term = e.forms;
      const heard = window.forms;
      const limit = threshold(term.units.length);
      const differ = bits(term.signature[0] ^ heard.signature[0]) + bits(term.signature[1] ^ heard.signature[1]);
      const close =
        differ <= limit * 2 &&
        Math.abs(term.units.length - heard.units.length) <= limit &&
        Math.abs(e.words - window.size) <= 1 &&
        term.fixed === heard.fixed;
      if (limit === 0 || !close) continue;
      const edits = within(term.units, heard.units, limit);
      if (edits !== null && edits > 0) hit(place, nearScore(edits, term.units.length), 2, edits);
    }
  }
}

function partition(sorted, below) {
  let low = 0;
  let high = sorted.length;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if (below(sorted[middle])) low = middle + 1;
    else high = middle;
  }
  return low;
}

function soundMatch(e, window, s) {
  if (e.forms.fixed !== window.forms.fixed) return null;
  const crossed = e.forms.bengali !== window.forms.bengali;
  if (!crossed) return s.layers.phonetic ? [soundScore(e.forms.key), 3] : null;
  if (!s.layers.transliterated) return null;
  const term = [...e.forms.latin];
  const edits = within(term, [...window.forms.latin], threshold(term.length));
  return [edits === null ? soundScore(e.forms.key) : nearScore(edits, term.length), 4];
}

function settingsOf(settings) {
  const given = settings ?? {};
  const layers = { ...DEFAULT_SETTINGS.layers, ...(given.layers ?? {}) };
  return { ...DEFAULT_SETTINGS, ...given, layers };
}

// ---- The choice among the matches ----

// The order of candidates for one window: score, kind (and distance), term, spelling.
function rank(a, b) {
  return b.score - a.score || b.prior - a.prior || a.kind - b.kind || a.distance - b.distance || a.term - b.term || a.entry - b.entry;
}

// The order within the prior band: prior, then as rank.
function priorRank(a, b) {
  return b.prior - a.prior || rank(a, b);
}

function rankSpan(span, band) {
  span.candidates.sort(rank);
  const top = span.candidates[0].score;
  let near = 0;
  while (near < span.candidates.length && span.candidates[near].score + band >= top) near += 1;
  const head = span.candidates.slice(0, near).sort(priorRank);
  span.candidates.splice(0, near, ...head);
  span.top = top;
}

function choose(lexicon, s, all, [text, list]) {
  const hits = all
    .filter((hit) => hit.score >= s.minScorePermille)
    .sort((a, b) => a.first - b.first || a.size - b.size || a.term - b.term || rank(a, b))
    .filter((hit, i, sorted) => {
      const before = sorted[i - 1];
      return !before || before.first !== hit.first || before.size !== hit.size || before.term !== hit.term;
    });
  const spans = [];
  for (const hit of hits) {
    const span = spans[spans.length - 1];
    if (span && span.first === hit.first && span.after === hit.first + hit.size) span.candidates.push(hit);
    else {
      const after = hit.first + hit.size;
      spans.push({ first: hit.first, after, start: list[hit.first].start, end: list[after - 1].end, candidates: [hit] });
    }
  }
  for (const span of spans) rankSpan(span, s.priorBandPermille);
  const length = (span) => span.end - span.start;
  spans.sort((a, b) => b.top - a.top || length(b) - length(a) || a.start - b.start);
  const chosen = [];
  for (const span of spans) {
    if (chosen.length >= s.maxProposals) break;
    if (chosen.every((kept) => !(kept.first < span.after && span.first < kept.after))) chosen.push(span);
  }
  chosen.sort((a, b) => a.start - b.start);
  const characters = [...String(text)];
  const attached = attach(chosen, list, characters);
  return chosen.map((span, i) => {
    const [best, ...rest] = span.candidates.map((hit) => candidate(lexicon, hit));
    return {
      span: [span.start, span.end],
      heard: characters.slice(span.start, span.end).join(""),
      ...best,
      others: rest.slice(0, s.maxOthers),
      attached: attached[i],
    };
  });
}

// For each chosen span, the fixed words right after it, or when none, right before it.
function attach(chosen, list, characters) {
  const taken = list.map(() => false);
  for (const span of chosen) for (let at = span.first; at < span.after; at += 1) taken[at] = true;
  const free = (at) => at >= 0 && at < list.length && !taken[at] && list[at].piece !== PLAIN;
  return chosen.map((span) => {
    let places = [];
    for (let at = span.after; free(at); at += 1) places.push(at);
    if (places.length === 0) {
      for (let at = span.first - 1; free(at); at -= 1) places.push(at);
      places.reverse();
    }
    for (const at of places) taken[at] = true;
    return places.map((at) => {
      const w = list[at];
      return { span: [w.start, w.end], text: characters.slice(w.start, w.end).join(""), kind: w.piece };
    });
  });
}

function candidate(lexicon, hit) {
  const term = lexicon._terms[hit.term];
  const found = {
    termId: term.id,
    termText: term.text,
    matched: lexicon._entries[hit.entry].spelling,
    scorePermille: hit.score,
    kind: KINDS[hit.kind],
  };
  if (hit.kind === 2) found.distance = hit.distance;
  return found;
}
