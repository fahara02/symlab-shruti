// Types of @fhr-den/symlab-shruti-nighantu: Nighantu, the term matcher, a port of the
// shruti-nighantu crate.

/** The most terms a lexicon may hold (50,000). */
export const MAX_TERMS: number;
/** The most aliases a term may have (16). */
export const MAX_ALIASES: number;
/** The most words a spelling may have after folding (6). */
export const MAX_TERM_WORDS: number;
/** The most characters a spelling or an id may have, as given (100). */
export const MAX_TERM_CHARS: number;
/** The most words a text may have for find (10,000). */
export const MAX_TEXT_WORDS: number;
/** The most units a lexicon may be given besides the defaults (64). */
export const MAX_UNITS: number;
/** The most characters a unit may have (16). */
export const MAX_UNIT_CHARS: number;
/** The units read right after a number without being given: metric and power units, Bengali abbreviations. */
export const DEFAULT_UNITS: readonly string[];

/** One term of your list. */
export interface Term {
  /** Your id: not empty, unique in the lexicon. */
  id: string;
  /** The term as it should be written. */
  text: string;
  /** Other spellings that stand for the same term (another script, a short form). */
  aliases?: string[];
  /** How likely you hold the term to be, a whole number from 0 (default) to 4294967295: among
   * candidates for the same span it ranks right after the score (or first, within priorBandPermille). */
  prior?: number;
}

/** A number, unit or pattern of counts ("1+0+1") next to a proposal, exactly as written. */
export interface Attached {
  span: [number, number];
  text: string;
  kind: "number" | "unit" | "pattern";
}

/** How a span matched a term; on equal scores, earlier in this list wins. */
export type Kind = "exact" | "folded" | "edit" | "phonetic" | "transliterated";

/** A term proposed for a span. */
export interface Candidate {
  termId: string;
  termText: string;
  /** The spelling that matched: the term's text or one of its aliases. */
  matched: string;
  /** How sure, in thousandths. */
  scorePermille: number;
  kind: Kind;
  /** The edits, only when kind is "edit". */
  distance?: number;
}

/** A span of the text that is probably a term: the best candidate and the next ones. */
export interface Proposal extends Candidate {
  /** The first character (code point) of the span and the one after its last. */
  span: [number, number];
  /** The span's text as given. */
  heard: string;
  /** The next candidates for the same span, best first. */
  others: Candidate[];
  /** The numbers, units and patterns right after the span (or, when none, right before it). */
  attached: Attached[];
}

/** Which layers are compared; every one by default. */
export interface Layers {
  exact?: boolean;
  folded?: boolean;
  edit?: boolean;
  phonetic?: boolean;
  transliterated?: boolean;
}

/** How find chooses; every field optional. */
export interface Settings {
  /** Candidates scoring less are dropped (600). */
  minScorePermille?: number;
  /** The most proposals for one text (32). */
  maxProposals?: number;
  /** The most other candidates kept with a proposal (3). */
  maxOthers?: number;
  layers?: Layers;
  /** How far below a span's best score a candidate may be and still rank by prior first (0). */
  priorBandPermille?: number;
}

export const DEFAULT_SETTINGS: Readonly<Required<Omit<Settings, "layers">> & { layers: Required<Layers> }>;

/** Why a lexicon was not built or a text not read. */
export class NighantuError extends Error {
  code:
    | "TOO_MANY_TERMS"
    | "EMPTY_ID"
    | "DUPLICATE_ID"
    | "TOO_MANY_ALIASES"
    | "TOO_LONG"
    | "EMPTY_SPELLING"
    | "TOO_MANY_WORDS"
    | "TEXT_TOO_LONG"
    | "TOO_MANY_UNITS"
    | "BAD_UNIT";
  unit?: string;
  units?: number;
  id?: string;
  index?: number;
  terms?: number;
  aliases?: number;
  chars?: number;
  words?: number;
}

/** A checked list of terms and its index. Throws a NighantuError for a list past the limits. */
export class Lexicon {
  /** `units` are read as units too, besides DEFAULT_UNITS (any case, only right after a number). */
  constructor(terms: Term[], options?: { units?: string[] });
  /** The terms, sorted by id. */
  readonly terms: Required<Term>[];
  /** The proposals for a text, in the order of the text. Never changes the text. */
  find(text: string, settings?: Settings): Proposal[];
}

/** The sound key: transliterated, then reduced to a consonant skeleton ("Dhaka" and "ঢাকা" are "DK"). */
export function soundKey(text: string): string;
/** A Latin spelling of a text: each Bengali letter and sign by a fixed table ("ঢাকা" is "dhaka"). */
export function transliterate(text: string): string;
