//! The word and character error rates.

use crate::align::{self, Counts, DELETION, DIAGONAL, INSERTION};
use crate::{MAX_ALIGN_CELLS, MAX_CHARS, MAX_WORDS, Normalise, Ratio, Side, TulaError};
use crate::{wide, within};

/// One step of the alignment, first word to last.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// The same word in both.
    Same(String),
    /// A reference word heard as another.
    Substitute {
        /// The reference word.
        reference: String,
        /// The word heard.
        hypothesis: String,
    },
    /// A reference word not heard.
    Delete(String),
    /// A word heard that the reference does not have.
    Insert(String),
}

/// The word error rate of one utterance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
    /// Words of the reference, after normalisation.
    pub words_ref: usize,
    /// Words of the hypothesis, after normalisation.
    pub words_hyp: usize,
    /// Reference words heard as others.
    pub substitutions: usize,
    /// Reference words not heard.
    pub deletions: usize,
    /// Words heard that the reference does not have.
    pub insertions: usize,
    /// The alignment, first word to last; empty from [`score_counts`].
    pub alignment: Vec<Step>,
}

impl Score {
    /// Substitutions, deletions and insertions.
    #[must_use]
    pub fn errors(&self) -> usize {
        self.substitutions
            .saturating_add(self.deletions)
            .saturating_add(self.insertions)
    }

    /// The word error rate: errors over reference words.
    #[must_use]
    pub fn wer(&self) -> Ratio {
        Ratio {
            part: wide(self.errors()),
            whole: wide(self.words_ref),
        }
    }
}

/// The character error rate of one utterance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharScore {
    /// Characters of the reference, after normalisation.
    pub chars_ref: usize,
    /// Characters of the hypothesis, after normalisation.
    pub chars_hyp: usize,
    /// Reference characters replaced.
    pub substitutions: usize,
    /// Reference characters missing.
    pub deletions: usize,
    /// Characters not in the reference.
    pub insertions: usize,
}

impl CharScore {
    /// Substitutions, deletions and insertions.
    #[must_use]
    pub fn errors(&self) -> usize {
        self.substitutions
            .saturating_add(self.deletions)
            .saturating_add(self.insertions)
    }

    /// The character error rate: errors over reference characters.
    #[must_use]
    pub fn cer(&self) -> Ratio {
        Ratio {
            part: wide(self.errors()),
            whole: wide(self.chars_ref),
        }
    }
}

/// The words of both texts, each within [`MAX_WORDS`].
fn both_words(
    reference: &str,
    hypothesis: &str,
    normaliser: &(impl Normalise + ?Sized),
) -> Result<(Vec<String>, Vec<String>), TulaError> {
    let reference = normaliser.words(reference);
    within(Side::Reference, reference.len(), MAX_WORDS)?;
    let hypothesis = normaliser.words(hypothesis);
    within(Side::Hypothesis, hypothesis.len(), MAX_WORDS)?;
    Ok((reference, hypothesis))
}

/// A score from counts, with no alignment.
fn from_counts(words_ref: usize, words_hyp: usize, counts: Counts) -> Score {
    let size = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
    Score {
        words_ref,
        words_hyp,
        substitutions: size(counts.substitutions),
        deletions: size(counts.deletions),
        insertions: size(counts.insertions),
        alignment: Vec::new(),
    }
}

/// The word error rate of `hypothesis` against `reference`, with the alignment (see the crate
/// docs for its tie-breaking and the empty texts).
///
/// # Errors
///
/// [`TulaError::TooLong`] past [`MAX_WORDS`]; [`TulaError::TooLongToAlign`] past
/// [`MAX_ALIGN_CELLS`] (then [`score_counts`] gives the same counts).
pub fn score(
    reference: &str,
    hypothesis: &str,
    normaliser: &(impl Normalise + ?Sized),
) -> Result<Score, TulaError> {
    let (reference, hypothesis) = both_words(reference, hypothesis, normaliser)?;
    let cells = reference
        .len()
        .saturating_add(1)
        .saturating_mul(hypothesis.len().saturating_add(1));
    if cells > MAX_ALIGN_CELLS {
        return Err(TulaError::TooLongToAlign { cells });
    }
    let (counts, path) = align::align(&reference, &hypothesis);
    let mut score = from_counts(reference.len(), hypothesis.len(), counts);
    score.alignment = path
        .into_iter()
        .filter_map(|(choice, row, column)| step(&reference, &hypothesis, choice, (row, column)))
        .collect();
    Ok(score)
}

/// The step of a choice that ends at `(row, column)`.
fn step(
    reference: &[String],
    hypothesis: &[String],
    choice: u8,
    at: (usize, usize),
) -> Option<Step> {
    let said =
        at.0.checked_sub(1)
            .and_then(|index| reference.get(index))
            .cloned();
    let heard =
        at.1.checked_sub(1)
            .and_then(|index| hypothesis.get(index))
            .cloned();
    match choice {
        DIAGONAL => {
            let (said, heard) = (said?, heard?);
            Some(if said == heard {
                Step::Same(said)
            } else {
                Step::Substitute {
                    reference: said,
                    hypothesis: heard,
                }
            })
        }
        DELETION => said.map(Step::Delete),
        INSERTION => heard.map(Step::Insert),
        _ => None,
    }
}

/// The counts of [`score`] without the alignment, in memory proportional to the shorter text.
///
/// # Errors
///
/// [`TulaError::TooLong`] past [`MAX_WORDS`].
pub fn score_counts(
    reference: &str,
    hypothesis: &str,
    normaliser: &(impl Normalise + ?Sized),
) -> Result<Score, TulaError> {
    let (reference, hypothesis) = both_words(reference, hypothesis, normaliser)?;
    let counts = align::counts(&reference, &hypothesis);
    Ok(from_counts(reference.len(), hypothesis.len(), counts))
}

/// The character error rate: Levenshtein over the characters (Unicode scalar values) of the
/// normalised texts, with the same tie-breaking. Spaces count as characters, and so does each
/// Bengali vowel sign, virama and other combining mark: `কি` is two characters.
///
/// # Errors
///
/// [`TulaError::TooLong`] past [`MAX_CHARS`].
pub fn cer(
    reference: &str,
    hypothesis: &str,
    normaliser: &(impl Normalise + ?Sized),
) -> Result<CharScore, TulaError> {
    let reference: Vec<char> = normaliser.normalise(reference).chars().collect();
    within(Side::Reference, reference.len(), MAX_CHARS)?;
    let hypothesis: Vec<char> = normaliser.normalise(hypothesis).chars().collect();
    within(Side::Hypothesis, hypothesis.len(), MAX_CHARS)?;
    let counts = from_counts(
        reference.len(),
        hypothesis.len(),
        align::counts(&reference, &hypothesis),
    );
    Ok(CharScore {
        chars_ref: counts.words_ref,
        chars_hyp: counts.words_hyp,
        substitutions: counts.substitutions,
        deletions: counts.deletions,
        insertions: counts.insertions,
    })
}
