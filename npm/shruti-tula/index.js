// @fhr-den/symlab-shruti-tula: Tula, the scorer. Word and character error rates, a fixed
// alignment, key terms and corpus sums, exactly as the shruti-tula crate. See index.d.ts.

export {
  MAX_WORDS,
  MAX_CHARS,
  MAX_ALIGN_CELLS,
  MAX_NUMBER_WORDS,
  DEFAULT_SETTINGS,
  EXACT_SETTINGS,
  TulaError,
  normalise,
  words,
  score,
  scoreCounts,
  cer,
  keyterms,
  permille,
  ratioValue,
  Corpus,
} from "./src/tula.js";
