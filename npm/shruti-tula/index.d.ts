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
