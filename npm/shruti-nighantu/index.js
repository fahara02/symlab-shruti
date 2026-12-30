// @fhr-den/symlab-shruti-nighantu: Nighantu, the term matcher. Finds the spans of recognised
// text that are probably a term of your list and proposes candidates, exactly as the
// shruti-nighantu crate. See index.d.ts.

export {
  MAX_TERMS,
  MAX_ALIASES,
  MAX_TERM_WORDS,
  MAX_TERM_CHARS,
  MAX_TEXT_WORDS,
  MAX_UNITS,
  MAX_UNIT_CHARS,
  DEFAULT_UNITS,
  DEFAULT_SETTINGS,
  NighantuError,
  Lexicon,
  soundKey,
  transliterate,
} from "./src/nighantu.js";
