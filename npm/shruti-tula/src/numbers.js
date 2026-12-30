// Numbers rewritten as canonical ASCII digits (settings.numbers = "digits"): a port of the
// crate's numbers.rs and number_words.rs, kept exact by the shared vectors. Whole numbers only
// (BigInt): a value is mantissa / 10^places.

/** The most words one number expression may take; a longer run is read in parts. */
export const MAX_NUMBER_WORDS = 32;

const MAX_MANTISSA = 10n ** 20n;
const MAX_PLACES = 12;
const MAX_LITERAL = 24;

function value(mantissa, places) {
  return mantissa <= MAX_MANTISSA && places <= MAX_PLACES ? { mantissa, places } : null;
}

const whole = (number) => ({ mantissa: BigInt(number), places: 0 });
const tenths = (number) => ({ mantissa: BigInt(number), places: 1 });
const HALF = tenths(5);

function trimmed(v) {
  let { mantissa, places } = v;
  while (places > 0 && mantissa % 10n === 0n) {
    mantissa /= 10n;
    places -= 1;
  }
  return { mantissa, places };
}

function aligned(a, b) {
  const places = Math.max(a.places, b.places);
  return [a.mantissa * 10n ** BigInt(places - a.places), b.mantissa * 10n ** BigInt(places - b.places), places];
}

function add(a, b) {
  const [left, right, places] = aligned(a, b);
  const sum = value(left + right, places);
  return sum && trimmed(sum);
}

function shift(v, exponent) {
  if (v.places >= exponent) {
    const shifted = value(v.mantissa, v.places - exponent);
    return shifted && trimmed(shifted);
  }
  return value(v.mantissa * 10n ** BigInt(exponent - v.places), 0);
}

function belowPower(v, exponent) {
  const [left, right] = aligned(v, whole(10n ** BigInt(exponent)));
  return left < right;
}

const countsBelow = (v, exponent) => v.mantissa > 0n && belowPower(v, exponent);
const isWhole = (v) => trimmed(v).places === 0;

function render(v) {
  const t = trimmed(v);
  const power = 10n ** BigInt(t.places);
  const integer = t.mantissa / power;
  if (t.places === 0) return integer.toString();
  return `${integer}.${(t.mantissa % power).toString().padStart(t.places, "0")}`;
}

function parseValue(literal) {
  const point = literal.indexOf(".");
  const [integer, fraction] = point < 0 ? [literal, ""] : [literal.slice(0, point), literal.slice(point + 1)];
  let mantissa = 0n;
  for (const character of integer + fraction) {
    if (character < "0" || character > "9") return null;
    mantissa = mantissa * 10n + BigInt(character);
    if (mantissa > MAX_MANTISSA) return null;
  }
  return value(mantissa, fraction.length);
}

/** A canonical digit literal of a run of ASCII digits, "," and "."; null when not one number. */
export function canonicalLiteral(run) {
  const point = run.indexOf(".");
  let [integer, fraction] = point < 0 ? [run, ""] : [run.slice(0, point), run.slice(point + 1)];
  if (fraction.includes(".") || fraction.includes(",")) return null;
  if (integer.includes(",") && !grouped(integer)) return null;
  integer = integer.replaceAll(",", "").replace(/^0+/, "");
  if (integer === "") integer = "0";
  fraction = fraction.replace(/0+$/, "");
  return fraction === "" ? integer : `${integer}.${fraction}`;
}

function grouped(integer) {
  const groups = integer.split(",").map((group) => group.length);
  const middle = groups.slice(1, -1);
  const alike = middle.every((size) => size === 2) || middle.every((size) => size === 3);
  return groups.length > 1 && groups[0] >= 1 && groups[0] <= 3 && groups.at(-1) === 3 && alike;
}

// ---- The words of numbers ----

const ZERO = { k: "zero" };
const unit = (n) => ({ k: "unit", n });
const tens = (n) => ({ k: "tens", n });
const wholeWord = (n) => ({ k: "whole", n });
const HALF_WORD = { k: "half" };
const fractionWord = (v) => ({ k: "fraction", v });
const number = (v) => ({ k: "number", v });
const HUNDRED = { k: "hundred" };
const scale = (e) => ({ k: "scale", e });
const POINT = { k: "point" };
const AND = { k: "and" };
const A = { k: "a" };
const ORDINAL = { k: "ordinal" };
const OTHER = { k: "other" };

const ENGLISH_UNITS = [
  "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
  "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const ENGLISH_TENS = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const ENGLISH_ORDINALS = new Set([
  "first", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth",
  "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth", "twentieth",
  "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth", "ninetieth", "hundredth",
  "thousandth", "millionth", "billionth",
]);
const ENGLISH_OTHERS = new Map([
  ["hundred", HUNDRED], ["thousand", scale(3)], ["lakh", scale(5)], ["million", scale(6)], ["crore", scale(7)],
  ["billion", scale(9)], ["point", POINT], ["and", AND], ["a", A],
]);

// The Bengali words for 0–99 in the normaliser's canonical spelling, standard spelling first.
const BENGALI_NUMBERS = new Map([
  ["শূন্য", 0], ["শুন্য", 0], ["এক", 1], ["দুই", 2], ["দু", 2], ["তিন", 3], ["চার", 4], ["পাঁচ", 5], ["ছয়", 6],
  ["সাত", 7], ["আট", 8], ["নয়", 9], ["দশ", 10], ["এগারো", 11], ["এগার", 11], ["বারো", 12], ["বার", 12],
  ["তেরো", 13], ["তের", 13], ["চোদ্দো", 14], ["চৌদ্দ", 14], ["চোদ্দ", 14], ["পনেরো", 15], ["পনের", 15], ["ষোলো", 16],
  ["ষোল", 16], ["সতেরো", 17], ["সতের", 17], ["আঠারো", 18], ["আঠার", 18], ["উনিশ", 19], ["ঊনিশ", 19], ["বিশ", 20],
  ["কুড়ি", 20], ["একুশ", 21], ["বাইশ", 22], ["তেইশ", 23], ["চব্বিশ", 24], ["পঁচিশ", 25], ["পচিশ", 25],
  ["ছাব্বিশ", 26], ["সাতাশ", 27], ["আটাশ", 28], ["উনত্রিশ", 29], ["ঊনত্রিশ", 29], ["ত্রিশ", 30], ["তিরিশ", 30],
  ["একত্রিশ", 31], ["বত্রিশ", 32], ["তেত্রিশ", 33], ["চৌত্রিশ", 34], ["চৌঁত্রিশ", 34], ["পঁয়ত্রিশ", 35],
  ["পয়ত্রিশ", 35], ["ছত্রিশ", 36], ["সাঁইত্রিশ", 37], ["সাইত্রিশ", 37], ["আটত্রিশ", 38], ["উনচল্লিশ", 39],
  ["ঊনচল্লিশ", 39], ["চল্লিশ", 40], ["একচল্লিশ", 41], ["বিয়াল্লিশ", 42], ["বেয়াল্লিশ", 42], ["তেতাল্লিশ", 43],
  ["চুয়াল্লিশ", 44], ["পঁয়তাল্লিশ", 45], ["পয়তাল্লিশ", 45], ["ছেচল্লিশ", 46], ["ছচল্লিশ", 46], ["সাতচল্লিশ", 47],
  ["আটচল্লিশ", 48], ["উনপঞ্চাশ", 49], ["ঊনপঞ্চাশ", 49], ["পঞ্চাশ", 50], ["একান্ন", 51], ["বাহান্ন", 52],
  ["বায়ান্ন", 52], ["তিপ্পান্ন", 53], ["চুয়ান্ন", 54], ["পঞ্চান্ন", 55], ["ছাপ্পান্ন", 56], ["সাতান্ন", 57],
  ["আটান্ন", 58], ["উনষাট", 59], ["ঊনষাট", 59], ["ষাট", 60], ["একষট্টি", 61], ["বাষট্টি", 62], ["তেষট্টি", 63],
  ["চৌষট্টি", 64], ["পঁয়ষট্টি", 65], ["পয়ষট্টি", 65], ["ছেষট্টি", 66], ["সাতষট্টি", 67], ["আটষট্টি", 68],
  ["উনসত্তর", 69], ["ঊনসত্তর", 69], ["সত্তর", 70], ["একাত্তর", 71], ["বাহাত্তর", 72], ["বাহাত্তোর", 72],
  ["তিয়াত্তর", 73], ["চুয়াত্তর", 74], ["পঁচাত্তর", 75], ["পচাত্তর", 75], ["ছিয়াত্তর", 76], ["সাতাত্তর", 77],
  ["আটাত্তর", 78], ["উনআশি", 79], ["ঊনআশি", 79], ["উনাশি", 79], ["আশি", 80], ["একাশি", 81], ["বিরাশি", 82],
  ["তিরাশি", 83], ["চুরাশি", 84], ["পঁচাশি", 85], ["পচাশি", 85], ["ছিয়াশি", 86], ["সাতাশি", 87], ["অষ্টাশি", 88],
  ["আটাশি", 88], ["উননব্বই", 89], ["ঊননব্বই", 89], ["নব্বই", 90], ["একানব্বই", 91], ["বিরানব্বই", 92],
  ["তিরানব্বই", 93], ["চুরানব্বই", 94], ["পঁচানব্বই", 95], ["পচানব্বই", 95], ["ছিয়ানব্বই", 96], ["সাতানব্বই", 97],
  ["আটানব্বই", 98], ["নিরানব্বই", 99],
]);
const BENGALI_OTHERS = new Map([
  ["সা\u09A1\u09BCে", HALF_WORD], ["দে\u09A1\u09BC", fractionWord(tenths(15))],
  ["আ\u09A1\u09BCাই", fractionWord(tenths(25))], ["শ", HUNDRED], ["শো", HUNDRED], ["শত", HUNDRED],
  ["হাজার", scale(3)], ["লাখ", scale(5)], ["লক্ষ", scale(5)], ["কোটি", scale(7)], ["দশমিক", POINT],
]);

function english(word) {
  const at = ENGLISH_UNITS.indexOf(word);
  if (at === 0) return ZERO;
  if (at > 0) return at <= 9 ? unit(at) : wholeWord(at);
  const t = ENGLISH_TENS.indexOf(word);
  if (t >= 0) return tens((t + 2) * 10);
  if (ENGLISH_ORDINALS.has(word)) return ORDINAL;
  return ENGLISH_OTHERS.get(word) ?? null;
}

function bengali(word) {
  const n = BENGALI_NUMBERS.get(word);
  if (n !== undefined) return n === 0 ? ZERO : wholeWord(n);
  return BENGALI_OTHERS.get(word) ?? null;
}

function bengaliCount(prefix) {
  if (prefix === "ছ") return wholeWord(6);
  if (prefix === "ন") return wholeWord(9);
  const kind = bengali(prefix);
  return kind && (kind.k === "whole" || kind.k === "fraction") ? kind : null;
}

const JOINS = new Set(["zero", "unit", "tens", "whole", "hundred"]);

function literal(word) {
  if (!/^[0-9.]+$/.test(word) || !/^[0-9]/.test(word) || !/[0-9]$/.test(word)) return null;
  if (word.split(".").length > 2 || word.length > MAX_LITERAL) return null;
  return parseValue(word);
}

function classify(word) {
  const v = literal(word);
  if (v) return [number(v)];
  if (/^[\x00-\x7f]*$/.test(word)) {
    const lower = word.toLowerCase();
    const kind = english(lower);
    if (kind) return [kind];
    const parts = lower.split("-").map((part) => english(part));
    if (parts.length > 1 && parts.every((part) => part && JOINS.has(part.k))) return parts;
    return [OTHER];
  }
  const kind = bengali(word);
  if (kind) return [kind];
  for (const suffix of ["শত", "শো", "শ"]) {
    if (word.endsWith(suffix) && word.length > suffix.length) {
      const count = bengaliCount(word.slice(0, -suffix.length));
      if (count) return [count, HUNDRED];
    }
  }
  return [OTHER];
}

// ---- The grammar ----

function small(kinds, at) {
  const kind = kinds[at];
  if (kind?.k === "tens") {
    if (kinds[at + 1]?.k === "unit") return [whole(kind.n + kinds[at + 1].n), at + 2];
    return [whole(kind.n), at + 1];
  }
  if (kind?.k === "unit" || kind?.k === "whole") return [whole(kind.n), at + 1];
  if (kind?.k === "number") return [kind.v, at + 1];
  return null;
}

function count(kinds, at) {
  const kind = kinds[at];
  if (!kind) return null;
  let found;
  let half = false;
  if (kind.k === "half") {
    const s = small(kinds, at + 1);
    if (!s) return null;
    const v = add(s[0], HALF);
    if (!v) return null;
    found = [v, s[1]];
    half = true;
  } else if (kind.k === "fraction") {
    found = [kind.v, at + 1];
    half = true;
  } else {
    found = small(kinds, at);
    if (!found) return null;
  }
  return { value: found[0], next: found[1], closed: half || !isWhole(found[0]) };
}

function afterHundred(kinds, at) {
  const start = kinds[at]?.k === "and" ? at + 1 : at;
  const s = small(kinds, start);
  return s && isWhole(s[0]) && countsBelow(s[0], 2) ? s : null;
}

function decimal(kinds, at) {
  if (kinds[at]?.k !== "point") return null;
  let digits = "";
  let next = at + 1;
  for (; next < kinds.length; next++) {
    const kind = kinds[next];
    if (kind.k === "zero") digits += "0";
    else if (kind.k === "unit" || kind.k === "whole") digits += String(kind.n);
    else break;
  }
  if (digits === "") return null;
  const parsed = parseValue(digits);
  const v = parsed && value(parsed.mantissa, digits.length);
  return v ? [v, next] : null;
}

function group(kinds, at) {
  let hundreds = false;
  let part;
  if (kinds[at]?.k === "a") {
    hundreds = kinds[at + 1]?.k === "hundred";
    if (!hundreds && kinds[at + 1]?.k !== "scale") return null;
    part = { value: whole(hundreds ? 100 : 1), next: hundreds ? at + 2 : at + 1, closed: false };
  } else {
    part = count(kinds, at);
    if (!part) return null;
  }
  if (!hundreds && kinds[part.next]?.k === "hundred" && countsBelow(part.value, 2)) {
    const v = shift(part.value, 2);
    if (!v) return null;
    part.value = v;
    part.next += 1;
    hundreds = true;
  }
  if (hundreds && !part.closed) {
    const rest = afterHundred(kinds, part.next);
    if (rest) {
      const v = add(part.value, rest[0]);
      if (!v) return null;
      part.value = v;
      part.next = rest[1];
    }
  }
  if (!part.closed) {
    const fraction = decimal(kinds, part.next);
    if (fraction) {
      const v = add(part.value, fraction[0]);
      if (!v) return null;
      part.value = v;
      part.next = fraction[1];
      part.closed = true;
    }
  }
  return part;
}

function expression(kinds) {
  if (kinds[0]?.k === "zero") return decimal(kinds, 1) ?? [whole(0), 1];
  let total = whole(0);
  let previous = null;
  let at = 0;
  let taken = 0;
  for (;;) {
    const part = group(kinds, at);
    if (!part) break;
    const next = kinds[part.next];
    const exponent = next?.k === "scale" ? next.e : null;
    const fits = (e) =>
      previous === null ? countsBelow(part.value, 3) : e < previous && countsBelow(part.value, previous - e);
    if (exponent !== null && fits(exponent)) {
      const scaled = shift(part.value, exponent);
      total = scaled && add(total, scaled);
      if (!total) return null;
      previous = exponent;
      at = part.next + 1;
      taken = at;
      if (part.closed) break;
      if (kinds[at]?.k === "and") at += 1;
    } else {
      if (previous === null || belowPower(part.value, previous)) {
        total = add(total, part.value);
        if (!total) return null;
        taken = part.next;
      }
      break;
    }
  }
  return taken > 0 ? [total, taken] : null;
}

const WHITESPACE_CHAR = /^[\t\n\v\f\r \u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]$/u;

function wordSpans(text) {
  const spans = [];
  let start = null;
  let index = 0;
  for (const character of text) {
    const space = WHITESPACE_CHAR.test(character);
    if (space && start !== null) {
      spans.push([start, index]);
      start = null;
    } else if (!space && start === null) {
      start = index;
    }
    index += character.length;
  }
  if (start !== null) spans.push([start, text.length]);
  return spans;
}

/** The text with every number expression rewritten as its canonical digits. */
export function rewrite(text) {
  const spans = wordSpans(text);
  const tokens = [];
  spans.forEach(([start, end], word) => {
    const kinds = classify(text.slice(start, end));
    kinds.forEach((kind, index) => tokens.push({ kind, word, first: index === 0, last: index === kinds.length - 1 }));
  });
  let out = "";
  let copied = 0;
  let at = 0;
  while (at < tokens.length) {
    const token = tokens[at];
    const found = token.first && token.kind.k !== "other" ? expressionAt(tokens, at) : null;
    if (!found) {
      at += 1;
      continue;
    }
    const [digits, taken] = found;
    out += text.slice(copied, spans[token.word][0]) + digits;
    copied = spans[tokens[at + taken - 1].word][1];
    at += taken;
  }
  return out + text.slice(copied);
}

// The longest expression at `at` that ends with a word: one that would end inside a word is
// read again without that word.
function expressionAt(tokens, at) {
  const window = tokens.slice(at, at + MAX_NUMBER_WORDS);
  const kinds = window.map((token) => token.kind);
  let limit = kinds.length;
  for (;;) {
    const found = expression(kinds.slice(0, limit));
    if (!found) return null;
    const [v, taken] = found;
    if (window[taken - 1].last) {
      return tokens[at + taken]?.kind.k === "ordinal" ? null : [render(v), taken];
    }
    limit = taken - 1;
    while (limit >= 0 && !window[limit].first) limit -= 1;
    if (limit <= 0) return null;
  }
}
