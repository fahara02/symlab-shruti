//! Key terms: the rare words that matter most, counted apart from the word error rate.

use crate::{MAX_WORDS, Normalise, Ratio, Side, TulaError, wide, within};

/// One key term's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermCount {
    /// The term as given.
    pub term: String,
    /// Its occurrences in the reference.
    pub reference: usize,
    /// Its occurrences in the hypothesis.
    pub hypothesis: usize,
}

/// How well the hypothesis has the key terms of the reference.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeytermScore {
    /// Occurrences of the terms in the reference.
    pub expected: usize,
    /// Of those, how many the hypothesis has: per term, the smaller of the two counts.
    pub found: usize,
    /// The terms (as given) the hypothesis has fewer times than the reference, in the order
    /// given.
    pub missed: Vec<String>,
    /// Occurrences in the hypothesis beyond the reference's, summed over the terms.
    pub false_alarms: usize,
    /// Every term counted, in the order given.
    pub terms: Vec<TermCount>,
}

impl KeytermScore {
    /// Occurrences missed over occurrences expected (`0/0` when none expected).
    #[must_use]
    pub fn miss_rate(&self) -> Ratio {
        Ratio {
            part: wide(self.expected.saturating_sub(self.found)),
            whole: wide(self.expected),
        }
    }
}

/// Non-overlapping occurrences of `term` in `words`, left to right.
fn occurrences(words: &[String], term: &[String]) -> usize {
    if term.is_empty() {
        return 0;
    }
    let mut found = 0_usize;
    let mut at = 0_usize;
    while let Some(window) = at
        .checked_add(term.len())
        .and_then(|end| words.get(at..end))
    {
        if window == term {
            found = found.saturating_add(1);
            at = at.saturating_add(term.len());
        } else {
            at = at.saturating_add(1);
        }
    }
    found
}

/// Counts each key term in both texts. A term is a word sequence after normalisation, so a
/// multi-word term matches only those words in that order. Terms are counted each on its own
/// (a term inside another is counted in both); a term that normalises to no words is skipped,
/// and one that normalises like an earlier term is counted once, under the earlier spelling.
/// The counts say nothing of where the terms are: a term said once and heard once elsewhere
/// is found.
///
/// # Errors
///
/// [`TulaError::TooLong`] past [`MAX_WORDS`].
pub fn keyterms(
    reference: &str,
    hypothesis: &str,
    terms: &[String],
    normaliser: &(impl Normalise + ?Sized),
) -> Result<KeytermScore, TulaError> {
    let said = normaliser.words(reference);
    within(Side::Reference, said.len(), MAX_WORDS)?;
    let heard = normaliser.words(hypothesis);
    within(Side::Hypothesis, heard.len(), MAX_WORDS)?;
    let mut seen: Vec<Vec<String>> = Vec::new();
    let mut score = KeytermScore::default();
    for term in terms {
        let words = normaliser.words(term);
        if words.is_empty() || seen.contains(&words) {
            continue;
        }
        let count = TermCount {
            term: term.clone(),
            reference: occurrences(&said, &words),
            hypothesis: occurrences(&heard, &words),
        };
        seen.push(words);
        tally(&mut score, count);
    }
    Ok(score)
}

/// Adds one term's counts to the score.
fn tally(score: &mut KeytermScore, count: TermCount) {
    score.expected = score.expected.saturating_add(count.reference);
    score.found = score
        .found
        .saturating_add(count.reference.min(count.hypothesis));
    score.false_alarms = score
        .false_alarms
        .saturating_add(count.hypothesis.saturating_sub(count.reference));
    if count.hypothesis < count.reference {
        score.missed.push(count.term.clone());
    }
    score.terms.push(count);
}
