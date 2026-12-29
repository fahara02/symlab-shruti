//! # shruti-tula
//!
//! Tula, the scorer: how far a recogniser's words are from a reference transcript. Pure and
//! deterministic: the same texts always give the same numbers and the same alignment, on every
//! machine, with no floating point in any decision.
//!
//! - [`Normaliser`]: one form for both texts before they are compared: lowercase, punctuation
//!   (Latin and the Bengali danda `।` `॥`) stripped, whitespace folded, Bengali digits mapped
//!   to ASCII or back, and the Bengali letters with two canonical spellings folded to one.
//! - [`score`]: the word error rate, by Levenshtein over words, with the [`Step`]s of the
//!   alignment. [`score_counts`] gives the same counts without the alignment, in memory
//!   proportional to the shorter text. [`cer`]: the character error rate.
//! - [`keyterms`]: how many of the key terms of the reference the hypothesis has, the terms
//!   missed and the ones it has more often than the reference (false alarms).
//! - [`Corpus`]: the sums over many utterances (a micro-average) and the worst of them.
//!
//! Rates are [`Ratio`]s of whole numbers; [`Ratio::permille`] rounds them once, half up, and
//! [`Ratio::as_f64`] is there for display.
//!
//! ## The alignment's tie-breaking
//!
//! A match costs 0; a substitution, deletion or insertion 1. Cell `(i, j)` of the table (the
//! first `i` reference words against the first `j` hypothesis words) takes the cheapest of its
//! three predecessors; on a tie it prefers the diagonal (a match or a substitution), then a
//! deletion, then an insertion. The alignment follows those choices back from the last cell,
//! so of all the alignments with the fewest errors it is always the same one, and
//! [`score_counts`] (which carries the counts forward along the same choices) gives the same
//! substitutions, deletions and insertions as [`score`].
//!
//! ## Empty texts
//!
//! An empty reference and an empty hypothesis: no errors, a rate of 0. An empty reference and
//! a hypothesis of `n` words: `n` insertions over 0 words, a rate with no value
//! ([`Ratio::permille`] is `None`, [`Ratio::as_f64`] is infinite). A reference of `n` words
//! and an empty hypothesis: `n` deletions, a rate of 1000 permille.

#![forbid(unsafe_code)]

mod align;
mod corpus;
mod keyterms;
mod normalise;
mod score;

use std::cmp::Ordering;
use std::fmt;

pub use corpus::{Corpus, Totals, Worst};
pub use keyterms::{KeytermScore, TermCount, keyterms};
pub use normalise::{Digits, Normaliser};
pub use score::{CharScore, Score, Step, cer, score, score_counts};

/// The most words a reference or a hypothesis may have, for [`score`], [`score_counts`] and
/// [`keyterms`]; longer texts are refused instead of allocating a huge table.
pub const MAX_WORDS: usize = 20_000;

/// The most characters (after normalisation) a text may have for [`cer`].
pub const MAX_CHARS: usize = 20_000;

/// The most cells of the alignment table [`score`] keeps (one byte each): (reference words +
/// 1) × (hypothesis words + 1). Longer pairs are scored by [`score_counts`].
pub const MAX_ALIGN_CELLS: usize = 16_777_216;

/// Which of the two texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The reference transcript.
    Reference,
    /// The recogniser's hypothesis.
    Hypothesis,
}

/// Why texts were not scored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TulaError {
    /// A text has more units (words, or characters for [`cer`]) than allowed.
    TooLong {
        /// Which text.
        side: Side,
        /// Its units after normalisation.
        units: usize,
        /// The most allowed.
        max: usize,
    },
    /// The alignment table would pass [`MAX_ALIGN_CELLS`]; use [`score_counts`].
    TooLongToAlign {
        /// The cells it would need.
        cells: usize,
    },
}

impl fmt::Display for TulaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TulaError::TooLong { side, units, max } => {
                write!(formatter, "{side:?} has {units} units, more than {max}")
            }
            TulaError::TooLongToAlign { cells } => write!(
                formatter,
                "aligning needs {cells} cells, more than {MAX_ALIGN_CELLS}"
            ),
        }
    }
}

impl std::error::Error for TulaError {}

/// A rate as a ratio of whole numbers: `part` errors (or misses) over `whole` units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ratio {
    /// The errors.
    pub part: u64,
    /// The units of the reference.
    pub whole: u64,
}

impl Ratio {
    /// The rate in thousandths, rounded half up; it may pass 1000 (more insertions than
    /// reference words). `0/0` is 0; `n/0` has no value.
    #[must_use]
    pub fn permille(self) -> Option<u64> {
        if self.whole == 0 {
            return (self.part == 0).then_some(0);
        }
        let doubled = u128::from(self.part)
            .saturating_mul(2_000)
            .saturating_add(u128::from(self.whole));
        let rounded = doubled.checked_div(u128::from(self.whole).saturating_mul(2))?;
        u64::try_from(rounded).ok()
    }

    /// The rate as a float, for display: `0/0` is 0, `n/0` infinite.
    #[must_use]
    // DEV-008: a float for display only; every count and decision stays in whole numbers.
    #[expect(clippy::float_arithmetic)]
    pub fn as_f64(self) -> f64 {
        if self.whole == 0 {
            return if self.part == 0 { 0.0 } else { f64::INFINITY };
        }
        let (mut part, mut whole) = (self.part, self.whole);
        while part > u64::from(u32::MAX) || whole > u64::from(u32::MAX) {
            part >>= 1;
            whole >>= 1;
        }
        let part = u32::try_from(part).unwrap_or(u32::MAX);
        let whole = u32::try_from(whole).unwrap_or(u32::MAX).max(1);
        f64::from(part) / f64::from(whole)
    }

    /// Compares two rates by value (`n/0` above every finite rate, `0/0` as 0).
    #[must_use]
    pub fn compare(self, other: Ratio) -> Ordering {
        let settle = |ratio: Ratio| {
            if ratio.part == 0 && ratio.whole == 0 {
                Ratio { part: 0, whole: 1 }
            } else {
                ratio
            }
        };
        let (left, right) = (settle(self), settle(other));
        let ours = u128::from(left.part).saturating_mul(u128::from(right.whole));
        let theirs = u128::from(right.part).saturating_mul(u128::from(left.whole));
        ours.cmp(&theirs)
    }
}

/// A count as a `u64`, for [`Ratio`].
fn wide(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// Refuses a text of more than `max` units.
fn within(side: Side, units: usize, max: usize) -> Result<(), TulaError> {
    if units > max {
        return Err(TulaError::TooLong { side, units, max });
    }
    Ok(())
}
