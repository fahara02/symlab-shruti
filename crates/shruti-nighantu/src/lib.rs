//! # shruti-nighantu
//!
//! Nighantu, the term matcher. A recogniser often mishears the rare words of a domain: names of
//! products, places, machine parts and people, said in Bengali, English or Bengali written in
//! Latin letters. Given the recognised text and the host's list of terms, Nighantu finds the
//! spans that are probably one of those terms and proposes candidates with scores. It never
//! changes the text: the host decides what to do with a proposal (ask the person, for one).
//!
//! Pure and deterministic: the same lexicon and text always give the same proposals, on every
//! machine, whatever order the terms were given in. Scores are whole thousandths (permille);
//! nothing reads the time or a random source.
//!
//! - [`Lexicon::new`] checks the terms (see the `MAX_` limits) and builds the index;
//!   [`Lexicon::with_units`] reads more units than the [`DEFAULT_UNITS`].
//! - [`Lexicon::find`] gives the [`Proposal`]s for a text; [`Lexicon::find_counted`] gives the
//!   same with the [`Work`] done, for a host that wants to bound it.
//!
//! ## Where it runs
//!
//! The main use is on the host, over committed text: the host matches what was written and
//! asks the person about the proposals it wants to show. A hub may later ask about a near miss
//! as a question, off unless turned on; the crate is ready for that: it does no input or
//! output, keeps no state between finds, and bounds its work (the limits, and
//! [`Lexicon::find_counted`]).
//!
//! ## Words and their forms
//!
//! A text is split into words at whitespace and punctuation (shruti-tula's marks: Latin
//! punctuation and symbols, the danda `।` and double danda `॥`, general punctuation), so
//! `turbine-7` is two words. Every word keeps its place in the original text, counted in
//! characters (Unicode scalar values), so a [`Proposal::span`] points into the text as given.
//! Each word has two forms:
//!
//! - *written*: as given, but with zero-width characters dropped and the Bengali letters with
//!   two canonical spellings folded to one (shruti-tula's
//!   [`Normaliser::exact`](shruti_tula::Normaliser::exact));
//! - *folded*: shruti-tula's default [`Normaliser`](shruti_tula::Normaliser) with Bengali
//!   digits made ASCII (lowercase, apostrophes dropped, zero-width characters dropped, Bengali
//!   spellings folded), then Latin letters with diacritics made plain (`é` is `e`, `ß` is
//!   `ss`, combining accents dropped).
//!
//! ## Numbers, units and patterns
//!
//! Before plain words, a word that starts with a digit is read as a *number* (ASCII or Bengali
//! digits, with at most one decimal part after `.` or `,`: `2.5`, `৫০০`) or a *pattern* of
//! counts (numbers joined by `+`: `1+0+1`), when it ends at a separator or at a unit written
//! straight after it (`500mg`). Right after a number (glued or after whitespace) a *unit* of
//! the lexicon's table is read (any case, followed by a separator): `500 mg`, `৫০০ মি.গ্রা.`.
//! Elsewhere the same letters are plain words. These fixed words are never matched loosely:
//! the exact and folded layers compare them like any word (`2 5` is not `25`), and the other
//! layers only match a window and a spelling whose fixed words are the same, comparing their
//! plain words alone. The fixed words right after a proposal's span (or, when none, right
//! before it) come with it as [`Proposal::attached`], exactly as written.
//!
//! ## The layers
//!
//! A *window* is a run of consecutive words. A term of `k` words is compared with windows of
//! `k - 1`, `k` and `k + 1` words (at least one), the folded words joined without spaces, so a
//! term heard split in two or two words heard as one is still found. Each spelling of a term
//! (its text and each alias) is compared on its own; per window and term the best layer counts.
//!
//! - [`Kind::Exact`], 1000: the written words are the spelling's, as many of them.
//! - [`Kind::Folded`], 950: the folded forms are equal.
//! - [`Kind::Edit`], 900 − ⌊1000·d / L⌋: the folded forms are `d` ≥ 1 edits apart, within the
//!   spelling's threshold.
//! - [`Kind::Phonetic`], 450 + 50·min(K, 6): the same sound key, both in the same script.
//! - [`Kind::Transliterated`]: the same sound key, one in Bengali letters and the other not;
//!   900 − ⌊1000·d / L⌋ when the two Latin spellings (see [`transliterate`]) are `d` edits of
//!   letters apart within the threshold of the spelling's Latin length `L`, else as Phonetic.
//!
//! The edit distance is the optimal string alignment distance (Damerau–Levenshtein with
//! adjacent transpositions, no substring edited twice) over *units*: a character with up to two
//! combining marks after it (a Bengali vowel sign, nukta, virama or candrabindu attaches to its
//! letter; further marks are ignored). `L` is the term's length in units; the threshold is 0
//! below 4 units (no edit matches), 1 for 4 to 6, 2 from 7 on.
//!
//! The sound key is written by this crate (see [`sound_key`]): Bengali letters are first
//! transliterated to a Latin spelling by a fixed table (see [`transliterate`]), then the Latin
//! letters are reduced to a consonant skeleton. `K` is the key's length; keys shorter than 2
//! and terms shorter than 3 units are not compared by sound.
//!
//! ## Choosing among the matches
//!
//! For each window the candidates are ordered by score (highest first), then the term's
//! [`Term::prior`] (highest first), then kind (in the order of [`Kind`]'s variants, a smaller
//! distance first), then term id, then the spelling's place (the text, then the aliases in the
//! order given). With [`FindSettings::prior_band_permille`] set, the candidates whose score is
//! within that band of the best come first by prior, then in the same order. Candidates below
//! [`FindSettings::min_score_permille`] are dropped. Windows that overlap are then settled
//! greedily: the window whose candidates have the highest score wins, then the one with the
//! longer span, then the earlier one; a window overlapping a winner is dropped. At most
//! [`FindSettings::max_proposals`] windows win; the proposals come in the order of the text.
//!
//! ## Cost
//!
//! Building is linear in the spellings (each kept in sorted maps, `O(n log n)`). For each
//! window, the exact, folded and sound layers are map lookups (`O(log n)`); the edit layer
//! scans the spellings whose length is within 2 units of the window's (a binary search over
//! spellings sorted by length), rejects most with one 64-bit test of the units each holds, and
//! runs a distance banded to the threshold (at most `5·L` cells) on the rest.

#![forbid(unsafe_code)]

mod choose;
mod distance;
mod find;
mod lexicon;
mod quantity;
mod sound;
mod text;

use std::fmt;

pub use lexicon::Lexicon;
pub use quantity::DEFAULT_UNITS;
pub use sound::{sound_key, transliterate};

/// The most terms a lexicon may hold.
pub const MAX_TERMS: usize = 50_000;
/// The most aliases a term may have.
pub const MAX_ALIASES: usize = 16;
/// The most words a spelling (a term's text or an alias) may have after folding.
pub const MAX_TERM_WORDS: usize = 6;
/// The most characters a spelling or an id may have, as given.
pub const MAX_TERM_CHARS: usize = 100;
/// The most words a text may have for [`Lexicon::find`].
pub const MAX_TEXT_WORDS: usize = 10_000;
/// The most units a lexicon may be given besides the [`DEFAULT_UNITS`].
pub const MAX_UNITS: usize = 64;
/// The most characters a unit may have.
pub const MAX_UNIT_CHARS: usize = 16;

/// One term of the host's list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Term {
    /// The host's id for the term: not empty, unique in the lexicon.
    pub id: String,
    /// The term as it should be written.
    pub text: String,
    /// Other spellings that stand for the same term (another script, a short form).
    pub aliases: Vec<String>,
    /// How likely the host holds the term to be (0 by default): among candidates for the same
    /// span, a higher prior ranks first when the scores are equal (or within
    /// [`FindSettings::prior_band_permille`] of the best).
    pub prior: u32,
}

/// How a span matched a term. The order of the variants breaks ties between equal scores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The words as written are the term's.
    Exact,
    /// The words are the term's once case, diacritics, spacing and Bengali spellings are folded.
    Folded,
    /// The folded forms are a few edits apart.
    Edit {
        /// The edits: substitutions, insertions, deletions and adjacent transpositions.
        distance: u8,
    },
    /// The same sound key, both spans in the same script.
    Phonetic,
    /// The same sound key, one span in Bengali letters and the other in Latin.
    Transliterated,
}

/// A term proposed for a span.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Candidate {
    /// The term's id.
    pub term_id: String,
    /// The term's text.
    pub term_text: String,
    /// The spelling that matched: the term's text or one of its aliases, as given.
    pub matched: String,
    /// How sure, in thousandths.
    pub score_permille: u16,
    /// How it matched.
    pub kind: Kind,
}

/// What a word next to a proposal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttachedKind {
    /// Digits (ASCII or Bengali), with at most one decimal part after `.` or `,`.
    Number,
    /// A unit right after a number (see [`DEFAULT_UNITS`] and [`Lexicon::with_units`]).
    Unit,
    /// A pattern of counts: numbers joined by `+`, such as `1+0+1`.
    Pattern,
}

/// A number, unit or pattern next to a proposal, kept exactly as written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Attached {
    /// Its first character and the one after its last, in the original text.
    pub span: (usize, usize),
    /// Its text as given.
    pub text: String,
    /// What it is.
    pub kind: AttachedKind,
}

/// A span of the text that is probably a term, with the best candidate and the next ones.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Proposal {
    /// The first character of the span and the one after its last, in the original text.
    pub span: (usize, usize),
    /// The span's text as given.
    pub heard: String,
    /// The best candidate's term id.
    pub term_id: String,
    /// The best candidate's term text.
    pub term_text: String,
    /// The best candidate's spelling that matched.
    pub matched: String,
    /// The best candidate's score, in thousandths.
    pub score_permille: u16,
    /// How the best candidate matched.
    pub kind: Kind,
    /// The next candidates for the same span, best first, at most
    /// [`FindSettings::max_others`].
    pub others: Vec<Candidate>,
    /// The numbers, units and patterns right after the span (or, when none follow it, right
    /// before it), in the order of the text.
    pub attached: Vec<Attached>,
}

/// Which layers are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layers {
    /// [`Kind::Exact`].
    pub exact: bool,
    /// [`Kind::Folded`].
    pub folded: bool,
    /// [`Kind::Edit`].
    pub edit: bool,
    /// [`Kind::Phonetic`].
    pub phonetic: bool,
    /// [`Kind::Transliterated`].
    pub transliterated: bool,
}

impl Default for Layers {
    fn default() -> Layers {
        Layers::ALL
    }
}

impl Layers {
    /// Every layer.
    pub const ALL: Layers = Layers {
        exact: true,
        folded: true,
        edit: true,
        phonetic: true,
        transliterated: true,
    };
}

/// How [`Lexicon::find`] chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FindSettings {
    /// Candidates scoring less are dropped (default 600).
    pub min_score_permille: u16,
    /// The most proposals for one text (default 32).
    pub max_proposals: usize,
    /// The most other candidates kept with a proposal (default 3).
    pub max_others: usize,
    /// The layers compared (default all).
    pub layers: Layers,
    /// How far below the best score of a span a candidate may be and still rank by its prior
    /// first (default 0: the prior only breaks equal scores).
    pub prior_band_permille: u16,
}

impl Default for FindSettings {
    fn default() -> FindSettings {
        FindSettings::new()
    }
}

impl FindSettings {
    /// The defaults: 600 permille at least, 32 proposals, 3 others, every layer, no prior band.
    #[must_use]
    pub const fn new() -> FindSettings {
        FindSettings {
            min_score_permille: 600,
            max_proposals: 32,
            max_others: 3,
            layers: Layers::ALL,
            prior_band_permille: 0,
        }
    }
}

/// What [`Lexicon::find_counted`] did, to bound the cost of a lexicon and a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Work {
    /// Windows compared.
    pub windows: u64,
    /// Spellings given the 64-bit test of the edit layer.
    pub band_checks: u64,
    /// Distances computed.
    pub distance_runs: u64,
    /// Cells of the distance tables filled.
    pub cells: u64,
}

/// The proposals for a text and the work done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Found {
    /// The proposals, in the order of the text.
    pub proposals: Vec<Proposal>,
    /// The work done.
    pub work: Work,
}

/// Why a lexicon was not built or a text not read.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NighantuError {
    /// More terms than [`MAX_TERMS`].
    TooManyTerms {
        /// The terms given.
        terms: usize,
    },
    /// A term has an empty id (its place in the list given).
    EmptyId {
        /// The term's place in the list, from 0.
        index: usize,
    },
    /// Two terms share an id.
    DuplicateId {
        /// The id.
        id: String,
    },
    /// A term has more aliases than [`MAX_ALIASES`].
    TooManyAliases {
        /// The term's id.
        id: String,
        /// Its aliases.
        aliases: usize,
    },
    /// A spelling (or the id) has more characters than [`MAX_TERM_CHARS`].
    TooLong {
        /// The term's id (cut to [`MAX_TERM_CHARS`] when the id itself is too long).
        id: String,
        /// The characters.
        chars: usize,
    },
    /// A spelling folds to no words.
    EmptySpelling {
        /// The term's id.
        id: String,
    },
    /// A spelling folds to more words than [`MAX_TERM_WORDS`].
    TooManyWords {
        /// The term's id.
        id: String,
        /// The words.
        words: usize,
    },
    /// A text has more words than [`MAX_TEXT_WORDS`].
    TextTooLong {
        /// The words.
        words: usize,
    },
    /// More units given than [`MAX_UNITS`].
    TooManyUnits {
        /// The units given.
        units: usize,
    },
    /// A unit given is empty, longer than [`MAX_UNIT_CHARS`], has whitespace or starts with a
    /// digit.
    BadUnit {
        /// The unit (cut to [`MAX_UNIT_CHARS`]).
        unit: String,
    },
}

impl fmt::Display for NighantuError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NighantuError::TooManyTerms { terms } => {
                write!(formatter, "{terms} terms, more than {MAX_TERMS}")
            }
            NighantuError::EmptyId { index } => write!(formatter, "term {index} has no id"),
            NighantuError::DuplicateId { id } => write!(formatter, "two terms have id {id:?}"),
            NighantuError::TooManyAliases { id, aliases } => {
                write!(
                    formatter,
                    "term {id:?} has {aliases} aliases, more than {MAX_ALIASES}"
                )
            }
            NighantuError::TooLong { id, chars } => write!(
                formatter,
                "term {id:?} has a spelling of {chars} characters, more than {MAX_TERM_CHARS}"
            ),
            NighantuError::EmptySpelling { id } => {
                write!(formatter, "term {id:?} has a spelling with no words")
            }
            NighantuError::TooManyWords { id, words } => write!(
                formatter,
                "term {id:?} has a spelling of {words} words, more than {MAX_TERM_WORDS}"
            ),
            NighantuError::TooManyUnits { units } => {
                write!(formatter, "{units} units, more than {MAX_UNITS}")
            }
            NighantuError::BadUnit { unit } => write!(formatter, "{unit:?} cannot be a unit"),
            NighantuError::TextTooLong { words } => {
                write!(
                    formatter,
                    "the text has {words} words, more than {MAX_TEXT_WORDS}"
                )
            }
        }
    }
}

impl std::error::Error for NighantuError {}
