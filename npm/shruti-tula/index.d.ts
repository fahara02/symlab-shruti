// Types of @fhr-den/symlab-shruti-tula: Tula, the scorer, a port of the shruti-tula crate.

/** How texts are normalised; every field optional, the defaults those of DEFAULT_SETTINGS. */
export interface Settings {
  /** Lowercase each character on its own (default true). */
  lowercase?: boolean;
  /** Remove apostrophes, turn every other mark (Latin, danda, double danda) to a space (true). */
  stripPunctuation?: boolean;
  /** Fold whitespace runs to one space and trim (true). Changes the CER, not the WER. */
  foldWhitespace?: boolean;
  /** Bengali digits to ASCII ("ascii"), ASCII to Bengali ("bengali"), or as written ("keep"). */
  digits?: "keep" | "ascii" | "bengali";
  /**
   * Numbers in digits or in English or Bengali words rewritten as canonical ASCII digits on
   * both sides ("digits": "twenty-five", "২৫" and "পঁচিশ" are all "25"; implies Bengali digits
   * as ASCII), or left as written ("keep", the default). See the crate's Numbers docs.
   */
  numbers?: "keep" | "digits";
}

/** A rate as whole numbers: part errors over whole reference units. */
export interface Ratio {
  part: number;
  whole: number;
}

/** One step: same, substituted (reference, heard), deleted, inserted. */
export type Step = ["=", string] | ["~", string, string] | ["-", string] | ["+", string];

export interface WordScore {
  wordsRef: number;
  wordsHyp: number;
  substitutions: number;
  deletions: number;
  insertions: number;
  errors: number;
  /** Empty from scoreCounts. */
  alignment: Step[];
  wer: Ratio;
  /** Thousandths, rounded half up; null for errors over an empty reference. */
  werPermille: number | null;
}

export interface CharScore {
  charsRef: number;
  charsHyp: number;
  substitutions: number;
  deletions: number;
  insertions: number;
  errors: number;
  cer: Ratio;
  cerPermille: number | null;
}

export interface TermCount {
  term: string;
  reference: number;
  hypothesis: number;
}

export interface KeytermScore {
  expected: number;
  found: number;
  missed: string[];
  falseAlarms: number;
  terms: TermCount[];
  missRate: Ratio;
}

export const MAX_WORDS: number;
export const MAX_CHARS: number;
export const MAX_ALIGN_CELLS: number;
/** The most words one number expression may take with numbers: "digits". */
export const MAX_NUMBER_WORDS: number;
export const DEFAULT_SETTINGS: Readonly<Required<Settings>>;
export const EXACT_SETTINGS: Readonly<Required<Settings>>;

export class TulaError extends Error {
  code: "TOO_LONG" | "TOO_LONG_TO_ALIGN";
  side?: "reference" | "hypothesis";
  units?: number;
  max?: number;
  cells?: number;
}

export function normalise(text: string, settings?: Settings): string;
export function words(text: string, settings?: Settings): string[];
export function score(reference: string, hypothesis: string, settings?: Settings): WordScore;
export function scoreCounts(reference: string, hypothesis: string, settings?: Settings): WordScore;
export function cer(reference: string, hypothesis: string, settings?: Settings): CharScore;
export function keyterms(
  reference: string,
  hypothesis: string,
  terms: string[],
  settings?: Settings,
): KeytermScore;
export function permille(ratio: Ratio): number | null;
export function ratioValue(ratio: Ratio): number;

export interface Totals {
  utterances: number;
  wordsRef: number;
  wordsHyp: number;
  substitutions: number;
  deletions: number;
  insertions: number;
  charsRef: number;
  charErrors: number;
  keytermsExpected: number;
  keytermsFound: number;
  keytermFalseAlarms: number;
}

export class Corpus {
  constructor(keepWorst?: number);
  readonly totals: Totals;
  /** Worst first: by WER, then errors, then the one added first. */
  readonly worst: { id: string; wer: Ratio }[];
  add(id: string, score: WordScore): void;
  addChars(score: CharScore): void;
  addKeyterms(score: KeytermScore): void;
  wer(): Ratio;
  cer(): Ratio;
  keytermMissRate(): Ratio;
}

// ---- Diarization: the diarization error rate (DER) and RTTM, exactly as kantha-core ----

/**
 * A whole number of samples: a Number while it is within Number.MAX_SAFE_INTEGER, a BigInt past
 * it (up to 2^64 - 1). Inputs may be either; outputs are Numbers whenever they fit.
 */
export type Samples = number | bigint;

/** A stretch of one speaker's speech, `[start, end)` in samples. */
export interface Segment {
  start: Samples;
  /** The sample after the last; greater than start. */
  end: Samples;
  /** A label: 1 to 64 ASCII letters, digits, `-`, `_`, `.` or `:`. */
  speaker: string;
}

/** How to score; every field optional. */
export interface DerSettings {
  /**
   * Samples on each side of every reference boundary left out of scoring (default 0, none; a
   * quarter of a second, 4000 at 16 kHz, is the usual choice).
   */
  collarSamples?: Samples;
  /** Leave out stretches where two or more reference speakers speak at once (default false). */
  skipOverlap?: boolean;
}

/** A scored comparison in samples, and the mapping of speakers it was scored with. */
export interface Der {
  /** Scored reference speech, counted once per speaker. */
  scored: Samples;
  /** Reference speech the hypothesis has nobody for. */
  missed: Samples;
  /** Hypothesis speech beyond the reference speakers. */
  falseAlarm: Samples;
  /** Reference speech given to the wrong speaker. */
  confusion: Samples;
  /** Each mapped pair [reference speaker, hypothesis speaker], in reference-name order. */
  mapping: [string, string][];
}

/** The most segments one side may hold (1,000,000). */
export const SEGMENTS_MAX: number;
/** The most speakers the smaller side may name (12): the mapping's work grows with 2^this. */
export const SPEAKERS_SMALLER_MAX: number;
/** The most speakers the larger side may name (1024). */
export const SPEAKERS_LARGER_MAX: number;

/** Why a comparison or an RTTM text was refused. */
export class DerError extends Error {
  kind: "badSegment" | "tooManySegments" | "tooManySpeakers" | "badRttm";
  /** badSegment: true on the reference side. */
  reference?: boolean;
  /** badSegment: the segment's index on its side (empty, backwards, or not a label). */
  index?: number;
  /** badRttm: the first bad line, counted from 1. */
  line?: number;
  /** badRttm: what is wrong there. */
  problem?: "TooFewFields" | "BadTime" | "Empty" | "BadSpeaker";
}

/**
 * The speaker segments of an RTTM text at `sampleRate`; with `file`, only that file's lines
 * (field 2). Only SPEAKER lines are read (field 4 the start, 5 the duration, 8 the speaker);
 * blank lines, `;;` lines and other types are skipped. Seconds become samples as text, half up.
 * Throws a DerError of kind "badRttm" naming the first bad line.
 */
export function parseRttm(
  text: string,
  options: { file?: string | null; sampleRate: number },
): Segment[];

/**
 * Decimal seconds ("12", "0.5", "3.125") as samples, rounded half up with no floating point;
 * null for a sign, an exponent, no digit before the point, more than 10 digits before or 9
 * after it, or more than 2^64 - 1 samples.
 */
export function secondsToSamples(text: string, sampleRate: number): Samples | null;

/**
 * Scores `hypothesis` against `reference`: `DER = (missed + falseAlarm + confusion) / scored`,
 * all in samples, as in the NIST evaluations, with the exact one-to-one mapping of speakers
 * that shares the most scored samples. Throws a DerError: "badSegment", "tooManySegments" or
 * "tooManySpeakers".
 */
export function der(reference: Segment[], hypothesis: Segment[], settings?: DerSettings): Der;
/** Missed, false alarm and confusion together. */
export function derErrors(d: Der): Samples;
/**
 * The rate in thousandths, rounded once, half up; it may pass 1000. With no scored reference
 * speech: 0 when there are no errors either, null (no rate) when there are some.
 */
export function derPermille(d: Der): Samples | null;
/** The sums of two scores, for a corpus (a micro-average); the mapping is left empty. */
export function derPlus(a: Der, b: Der): Der;
