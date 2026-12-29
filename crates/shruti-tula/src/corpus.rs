//! Many utterances scored together.

use crate::{CharScore, KeytermScore, Ratio, Score, wide};

/// The sums over every utterance added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// Utterances added.
    pub utterances: u64,
    /// Reference words.
    pub words_ref: u64,
    /// Hypothesis words.
    pub words_hyp: u64,
    /// Words substituted.
    pub substitutions: u64,
    /// Words deleted.
    pub deletions: u64,
    /// Words inserted.
    pub insertions: u64,
    /// Reference characters (from the [`CharScore`]s added).
    pub chars_ref: u64,
    /// Character errors.
    pub char_errors: u64,
    /// Key-term occurrences expected.
    pub keyterms_expected: u64,
    /// Key-term occurrences found.
    pub keyterms_found: u64,
    /// Key-term false alarms.
    pub keyterm_false_alarms: u64,
}

impl Totals {
    /// The corpus word error rate: all errors over all reference words (a micro-average, so a
    /// long utterance weighs more than a short one).
    #[must_use]
    pub fn wer(&self) -> Ratio {
        let errors = self
            .substitutions
            .saturating_add(self.deletions)
            .saturating_add(self.insertions);
        Ratio {
            part: errors,
            whole: self.words_ref,
        }
    }

    /// The corpus character error rate.
    #[must_use]
    pub fn cer(&self) -> Ratio {
        Ratio {
            part: self.char_errors,
            whole: self.chars_ref,
        }
    }

    /// Key-term occurrences missed over those expected.
    #[must_use]
    pub fn keyterm_miss_rate(&self) -> Ratio {
        Ratio {
            part: self.keyterms_expected.saturating_sub(self.keyterms_found),
            whole: self.keyterms_expected,
        }
    }
}

/// One of the worst utterances.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worst {
    /// The utterance's id, as given.
    pub id: String,
    /// Its word error rate.
    pub wer: Ratio,
}

/// Sums many utterances and keeps the worst of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Corpus {
    /// The sums.
    totals: Totals,
    /// The worst so far, worst first.
    worst: Vec<Worst>,
    /// How many worst to keep.
    keep: usize,
}

impl Corpus {
    /// An empty corpus that keeps the `keep_worst` utterances of highest word error rate.
    #[must_use]
    pub fn new(keep_worst: usize) -> Corpus {
        Corpus {
            totals: Totals::default(),
            worst: Vec::new(),
            keep: keep_worst,
        }
    }

    /// Adds an utterance's word score.
    pub fn add(&mut self, id: &str, score: &Score) {
        let totals = &mut self.totals;
        totals.utterances = totals.utterances.saturating_add(1);
        totals.words_ref = totals.words_ref.saturating_add(wide(score.words_ref));
        totals.words_hyp = totals.words_hyp.saturating_add(wide(score.words_hyp));
        totals.substitutions = totals
            .substitutions
            .saturating_add(wide(score.substitutions));
        totals.deletions = totals.deletions.saturating_add(wide(score.deletions));
        totals.insertions = totals.insertions.saturating_add(wide(score.insertions));
        self.rank(Worst {
            id: id.to_owned(),
            wer: score.wer(),
        });
    }

    /// Adds an utterance's character score.
    pub fn add_chars(&mut self, score: &CharScore) {
        let totals = &mut self.totals;
        totals.chars_ref = totals.chars_ref.saturating_add(wide(score.chars_ref));
        totals.char_errors = totals.char_errors.saturating_add(wide(score.errors()));
    }

    /// Adds an utterance's key-term score.
    pub fn add_keyterms(&mut self, score: &KeytermScore) {
        let totals = &mut self.totals;
        totals.keyterms_expected = totals
            .keyterms_expected
            .saturating_add(wide(score.expected));
        totals.keyterms_found = totals.keyterms_found.saturating_add(wide(score.found));
        totals.keyterm_false_alarms = totals
            .keyterm_false_alarms
            .saturating_add(wide(score.false_alarms));
    }

    /// The sums so far.
    #[must_use]
    pub const fn totals(&self) -> &Totals {
        &self.totals
    }

    /// The worst utterances, worst first: by word error rate, then by errors, then the one
    /// added first.
    #[must_use]
    pub fn worst(&self) -> &[Worst] {
        &self.worst
    }

    /// Places an utterance among the worst.
    fn rank(&mut self, entry: Worst) {
        if self.keep == 0 {
            return;
        }
        self.worst.push(entry);
        self.worst.sort_by(|left, right| {
            right
                .wer
                .compare(left.wer)
                .then(right.wer.part.cmp(&left.wer.part))
        });
        self.worst.truncate(self.keep);
    }
}
