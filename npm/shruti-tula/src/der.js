// The diarization error rate and the RTTM reader: a port of kantha-core's score module (der,
// mapping, sweep, rttm), kept exact by the shared vectors (crates/shruti-tula/tests/der/).
// Whole samples only; the same segments give the same counts and the same mapping as in Rust.
//
// Samples are plain Numbers while they stay within Number.MAX_SAFE_INTEGER. Past that (a clock
// longer than 2^53 samples, or a count of speakers times samples beyond it) the work is done in
// BigInt with Rust's u64 saturation, and a value too large for a Number is given as a BigInt.

/** The most segments one side may hold. */
export const SEGMENTS_MAX = 1_000_000;
/** The most speakers the smaller side may name: the mapping's work grows with 2 to this power. */
export const SPEAKERS_SMALLER_MAX = 12;
/** The most speakers the larger side may name. */
export const SPEAKERS_LARGER_MAX = 1024;

const FRACTION_DIGITS_MAX = 9;
const WHOLE_DIGITS_MAX = 10;
const U64_MAX = (1n << 64n) - 1n;
const U32_MAX = 2 ** 32 - 1;
const SAFE = BigInt(Number.MAX_SAFE_INTEGER);
const NOBODY = 255;

// Rust's char::is_whitespace, exactly, as str::split_whitespace uses it.
const WHITESPACE = /[\t\n\v\f\r \u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]+/u;
const LABEL = /^[A-Za-z0-9\-_.:]{1,64}$/;

/**
 * Why a comparison or an RTTM text was refused: kind "badSegment" (with reference, index),
 * "tooManySegments", "tooManySpeakers", or "badRttm" (with line, problem).
 */
export class DerError extends Error {
  constructor(kind, message, details) {
    super(message);
    this.name = "DerError";
    this.kind = kind;
    Object.assign(this, details);
  }
}

// A BigInt as a Number when it is safe, else as it is.
const out = (value) => (value <= SAFE ? Number(value) : value);
const saturated = (value) => (value > U64_MAX ? U64_MAX : value);
const isLabel = (text) => typeof text === "string" && LABEL.test(text);

function isSample(value) {
  if (typeof value === "bigint") return value >= 0n && value <= U64_MAX;
  return Number.isSafeInteger(value) && value >= 0;
}

function sampleRateOf(sampleRate) {
  if (!Number.isInteger(sampleRate) || sampleRate < 0 || sampleRate > U32_MAX) {
    throw new TypeError(`sampleRate must be a whole number from 0 to ${U32_MAX}`);
  }
  return BigInt(sampleRate);
}

// The digits before and after the point; null unless digits with at most one point, in limits.
function decimalParts(text) {
  const point = text.indexOf(".");
  const whole = point < 0 ? text : text.slice(0, point);
  const fraction = point < 0 ? "" : text.slice(point + 1);
  const digitsOnly = (part) => /^[0-9]*$/.test(part);
  if (whole.length === 0 || whole.length > WHOLE_DIGITS_MAX || !digitsOnly(whole)) return null;
  if (fraction.length > FRACTION_DIGITS_MAX || !digitsOnly(fraction)) return null;
  return [whole, fraction];
}

function secondsBig(text, rate) {
  const parts = decimalParts(String(text));
  if (parts === null) return null;
  const [whole, fraction] = parts;
  const scale = 10n ** BigInt(fraction.length);
  const fractionValue = fraction.length === 0 ? 0n : BigInt(fraction);
  const samples = BigInt(whole) * rate + (fractionValue * rate * 2n + scale) / (scale * 2n);
  return samples > U64_MAX ? null : samples;
}

/**
 * Decimal seconds ("12", "0.5", "3.125") as samples at `sampleRate`, rounded half up, read as
 * text with no floating point; null for anything else (a sign, an exponent, no digit before
 * the point, more than 10 digits before it or 9 after it, or past 2^64 - 1 samples). A Number,
 * or a BigInt past Number.MAX_SAFE_INTEGER.
 */
export function secondsToSamples(text, sampleRate) {
  const samples = secondsBig(text, sampleRateOf(sampleRate));
  return samples === null ? null : out(samples);
}

function rttmSegment(fields, rate) {
  if (fields.length < 8) return "TooFewFields";
  const start = secondsBig(fields[3], rate);
  const length = secondsBig(fields[4], rate);
  if (start === null || length === null) return "BadTime";
  if (length === 0n) return "Empty";
  const end = start + length;
  if (end > U64_MAX) return "BadTime";
  if (!isLabel(fields[7])) return "BadSpeaker";
  return { start: out(start), end: out(end), speaker: fields[7] };
}

/**
 * The speaker segments of an RTTM text at `sampleRate`; with `file`, only the lines of that file
 * (field 2). Only SPEAKER lines are read: field 4 the start, field 5 the duration, field 8 the
 * speaker. Throws a DerError of kind "badRttm" with the first bad line (from 1) and its problem.
 */
export function parseRttm(text, { file = null, sampleRate } = {}) {
  const rate = sampleRateOf(sampleRate);
  const segments = [];
  const lines = String(text).split("\n");
  for (let index = 0; index < lines.length; index++) {
    const fields = lines[index].split(WHITESPACE).filter((field) => field.length > 0);
    if (fields[0] !== "SPEAKER" || (file !== null && file !== undefined && fields[1] !== file)) {
      continue;
    }
    const segment = rttmSegment(fields, rate);
    if (typeof segment === "string") {
      const line = index + 1;
      throw new DerError("badRttm", `RTTM line ${line}: ${segment}`, { line, problem: segment });
    }
    segments.push(segment);
  }
  return segments;
}

// ---- The walk along the clock ----

const byteOrder = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

// The speakers a side names, each once, in name order, with their index.
function names(segments) {
  const sorted = [...new Set(segments.map((segment) => segment.speaker))].sort(byteOrder);
  return new Map(sorted.map((name, index) => [name, index]));
}

function checked(segments, reference) {
  segments.forEach((segment, index) => {
    const { start, end, speaker } = segment ?? {};
    const fits = isSample(start) && isSample(end) && isLabel(speaker);
    if (!fits || !(BigInt(start) < BigInt(end))) {
      const side = reference ? "reference" : "hypothesis";
      throw new DerError("badSegment", `${side} segment ${index} is empty, backwards or unnamed`, {
        reference,
        index,
      });
    }
  });
}

function insertSorted(list, value) {
  let low = 0;
  let high = list.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (list[middle] < value) low = middle + 1;
    else high = middle;
  }
  if (list[low] === value) list.splice(low, 1);
  else list.splice(low, 0, value);
}

// Calls `visit(samples, reference, hypothesis, inCollar)` for every stretch where anything is
// going on, in order along the clock. Speaker lists are ascending; one speaker counts once.
function sweep(sides, visit) {
  const { boundaries } = sides;
  const counts = [
    new Uint32Array(sides.referenceSpeakers),
    new Uint32Array(sides.hypothesisSpeakers),
  ];
  const speaking = [[], []];
  let collars = 0;
  let index = 0;
  while (index < boundaries.length) {
    const at = boundaries[index].at;
    while (index < boundaries.length && boundaries[index].at === at) {
      const { side, speaker, opens } = boundaries[index];
      index += 1;
      if (side === 2) {
        collars = opens ? collars + 1 : Math.max(0, collars - 1);
        continue;
      }
      const was = counts[side][speaker] > 0;
      const open = counts[side][speaker];
      counts[side][speaker] = opens ? open + 1 : Math.max(0, open - 1);
      if (was !== counts[side][speaker] > 0) insertSorted(speaking[side], speaker);
    }
    if (index >= boundaries.length) break;
    const samples = boundaries[index].at - at;
    const busy = speaking[0].length > 0 || speaking[1].length > 0 || collars > 0;
    if (busy) visit(samples, speaking[0], speaking[1], collars > 0);
  }
}

function boundariesOf(reference, hypothesis, referenceNames, hypothesisNames, collar, big) {
  const value = big ? BigInt : Number;
  const zero = value(0);
  const boundaries = [];
  const add = (start, end, side, speaker) => {
    boundaries.push({ at: value(start), side, speaker, opens: true });
    boundaries.push({ at: value(end), side, speaker, opens: false });
  };
  for (const s of reference) add(s.start, s.end, 0, referenceNames.get(s.speaker));
  for (const s of hypothesis) add(s.start, s.end, 1, hypothesisNames.get(s.speaker));
  const width = value(collar);
  if (width > zero) {
    for (const s of reference) {
      for (const boundary of [value(s.start), value(s.end)]) {
        const start = boundary > width ? boundary - width : zero;
        const end = big ? saturated(boundary + width) : boundary + width;
        if (start < end) add(start, end, 2, 0);
      }
    }
  }
  boundaries.sort((a, b) => byteOrder(a.at, b.at));
  return boundaries;
}

// ---- The best one-to-one mapping ----

// The best mapping of every row to a distinct column or to nobody; columns the smaller side.
function assign(rows, columns, cell, big) {
  const subsets = 1 << columns;
  const add = big ? (a, b) => saturated(a + b) : (a, b) => a + b;
  let best = new Array(subsets).fill(null);
  best[0] = big ? 0n : 0;
  const choices = new Uint8Array(rows * subsets).fill(NOBODY);
  for (let row = 0; row < rows; row++) {
    const next = new Array(subsets).fill(null);
    const base = row * subsets;
    const keep = (subset, total, choice) => {
      if (next[subset] === null || total > next[subset]) {
        next[subset] = total;
        choices[base + subset] = choice;
      }
    };
    for (let subset = 0; subset < subsets; subset++) {
      const total = best[subset];
      if (total === null) continue;
      keep(subset, total, NOBODY);
      for (let column = 0; column < columns; column++) {
        const bit = 1 << column;
        if ((subset & bit) === 0) keep(subset | bit, add(total, cell(row, column)), column);
      }
    }
    best = next;
  }
  let taken = 0;
  let kept = big ? 0n : 0;
  for (let subset = 0; subset < subsets; subset++) {
    if (best[subset] !== null && best[subset] > kept) [taken, kept] = [subset, best[subset]];
  }
  const mapping = new Array(rows).fill(null);
  for (let row = rows - 1; row >= 0; row--) {
    const column = choices[row * subsets + taken];
    if (column !== NOBODY) {
      taken &= ~(1 << column);
      mapping[row] = column;
    }
  }
  return mapping;
}

// For each reference speaker (row), the hypothesis speaker (column) it maps to, or null.
function bestMapping(overlap, rows, columns) {
  let sum = 0n;
  for (const shared of overlap) sum += BigInt(shared);
  const big = sum > SAFE;
  const cells = big ? overlap.map((shared) => BigInt(shared)) : overlap.map(Number);
  if (columns <= rows) return assign(rows, columns, (r, c) => cells[r * columns + c], big);
  const byColumn = assign(columns, rows, (r, c) => cells[c * columns + r], big);
  const byRow = new Array(rows).fill(null);
  byColumn.forEach((row, column) => {
    if (row !== null) byRow[row] = column;
  });
  return byRow;
}

// ---- Scoring ----

/**
 * Scores `hypothesis` against `reference` (segments `{ start, end, speaker }` in samples, end
 * excluded): `{ scored, missed, falseAlarm, confusion, mapping }`, the mapping the one-to-one
 * pairing of speakers sharing the most scored samples, as [reference, hypothesis] pairs in
 * reference-name order. Stretches within `collarSamples` of a reference boundary are not
 * scored; with `skipOverlap`, neither are those where two or more reference speakers speak.
 * Throws a DerError: "badSegment", "tooManySegments" or "tooManySpeakers".
 */
export function der(reference, hypothesis, { collarSamples = 0, skipOverlap = false } = {}) {
  if (!isSample(collarSamples)) {
    throw new TypeError("collarSamples must be a whole number of samples");
  }
  if (reference.length > SEGMENTS_MAX || hypothesis.length > SEGMENTS_MAX) {
    throw new DerError("tooManySegments", `more than ${SEGMENTS_MAX} segments on a side`, {});
  }
  checked(reference, true);
  checked(hypothesis, false);
  const referenceNames = names(reference);
  const hypothesisNames = names(hypothesis);
  const rows = referenceNames.size;
  const columns = hypothesisNames.size;
  const smaller = Math.min(rows, columns);
  if (smaller > SPEAKERS_SMALLER_MAX || Math.max(rows, columns) > SPEAKERS_LARGER_MAX) {
    throw new DerError("tooManySpeakers", `${rows} and ${columns} speakers are too many`, {});
  }
  let largest = BigInt(collarSamples);
  for (const s of [...reference, ...hypothesis]) {
    if (BigInt(s.end) > largest) largest = BigInt(s.end);
  }
  const big = largest + BigInt(collarSamples) > SAFE;
  const named = [referenceNames, hypothesisNames];
  const sides = {
    boundaries: boundariesOf(reference, hypothesis, ...named, collarSamples, big),
    referenceSpeakers: rows,
    hypothesisSpeakers: columns,
  };
  const isScored = (said, inCollar) => !inCollar && !(skipOverlap && said.length > 1);

  const overlap = new Array(rows * columns).fill(big ? 0n : 0);
  sweep(sides, (samples, said, heard, inCollar) => {
    if (!isScored(said, inCollar)) return;
    for (const row of said) for (const column of heard) overlap[row * columns + column] += samples;
  });
  const mapping = bestMapping(overlap, rows, columns);

  const totals = { scored: 0n, missed: 0n, falseAlarm: 0n, confusion: 0n };
  const addTimes = (key, speakers, samples) => {
    if (speakers > 0) totals[key] = saturated(totals[key] + BigInt(speakers) * samples);
  };
  sweep(sides, (samples, said, heard, inCollar) => {
    if (!isScored(said, inCollar)) return;
    const length = BigInt(samples);
    let correct = 0;
    for (const row of said) if (mapping[row] !== null && heard.includes(mapping[row])) correct += 1;
    addTimes("scored", said.length, length);
    addTimes("missed", Math.max(0, said.length - heard.length), length);
    addTimes("falseAlarm", Math.max(0, heard.length - said.length), length);
    addTimes("confusion", Math.max(0, Math.min(said.length, heard.length) - correct), length);
  });

  const hypothesisByIndex = [...hypothesisNames.keys()];
  const pairs = [];
  for (const [name, row] of referenceNames) {
    if (mapping[row] !== null) pairs.push([name, hypothesisByIndex[mapping[row]]]);
  }
  return {
    scored: out(totals.scored),
    missed: out(totals.missed),
    falseAlarm: out(totals.falseAlarm),
    confusion: out(totals.confusion),
    mapping: pairs,
  };
}

/** Missed, false alarm and confusion together (saturating at 2^64 - 1, as in Rust). */
export function derErrors(d) {
  return out(saturated(BigInt(d.missed) + BigInt(d.falseAlarm) + BigInt(d.confusion)));
}

/**
 * The rate in thousandths, rounded once, half up (it may pass 1000). With no scored reference
 * speech it is 0 when there are no errors either, and null (no rate) when there are some.
 */
export function derPermille(d) {
  const errors = BigInt(derErrors(d));
  const scored = BigInt(d.scored);
  if (scored === 0n) return errors === 0n ? 0 : null;
  const rounded = (errors * 2000n + scored) / (scored * 2n);
  return rounded > U64_MAX ? null : out(rounded);
}

/** The sums of two scores, for a corpus (a micro-average); the mapping is not carried. */
export function derPlus(a, b) {
  const sum = (key) => out(saturated(BigInt(a[key]) + BigInt(b[key])));
  return {
    scored: sum("scored"),
    missed: sum("missed"),
    falseAlarm: sum("falseAlarm"),
    confusion: sum("confusion"),
    mapping: [],
  };
}
