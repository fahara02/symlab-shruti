//! Scoring one hearing against what was said: both texts are put in the form the language
//! compares words in, aligned, and every edit is counted, with the edits that touch a decisive
//! word (a side, a negation, a number) counted again on their own.

use serde::Serialize;
use shruti_core::Language;

use crate::align::{Edit, align};

/// The edits of one or more hearings. Sums of counts saturate; they never wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    /// Words said.
    pub reference_words: u64,
    /// Words heard as another word.
    pub substitutions: u64,
    /// Words said and not heard.
    pub deletions: u64,
    /// Words heard and not said.
    pub insertions: u64,
    /// Decisive words said.
    pub decisive_words: u64,
    /// Substitutions where the word said or the word heard is decisive.
    pub decisive_substitutions: u64,
    /// Decisive words said and not heard: a dropped "not" is the worst error there is.
    pub decisive_deletions: u64,
    /// Decisive words heard and not said.
    pub decisive_insertions: u64,
}

impl Counts {
    /// Adds another hearing's counts.
    pub fn add(&mut self, other: &Counts) {
        self.reference_words = self.reference_words.saturating_add(other.reference_words);
        self.substitutions = self.substitutions.saturating_add(other.substitutions);
        self.deletions = self.deletions.saturating_add(other.deletions);
        self.insertions = self.insertions.saturating_add(other.insertions);
        self.decisive_words = self.decisive_words.saturating_add(other.decisive_words);
        self.decisive_substitutions = self
            .decisive_substitutions
            .saturating_add(other.decisive_substitutions);
        self.decisive_deletions = self
            .decisive_deletions
            .saturating_add(other.decisive_deletions);
        self.decisive_insertions = self
            .decisive_insertions
            .saturating_add(other.decisive_insertions);
    }

    /// Substitutions, deletions and insertions.
    #[must_use]
    pub const fn errors(&self) -> u64 {
        self.substitutions
            .saturating_add(self.deletions)
            .saturating_add(self.insertions)
    }

    /// Edits that touch a decisive word.
    #[must_use]
    pub const fn decisive_errors(&self) -> u64 {
        self.decisive_substitutions
            .saturating_add(self.decisive_deletions)
            .saturating_add(self.decisive_insertions)
    }

    /// Word error rate in thousandths: errors per word said. It passes 1000 when more words
    /// are inserted than were said. None when nothing was said.
    #[must_use]
    pub fn word_error_permille(&self) -> Option<u64> {
        permille(self.errors(), self.reference_words)
    }

    /// Decisive-word error rate in thousandths: edits touching a decisive word per decisive
    /// word said. None when no decisive word was said.
    #[must_use]
    pub fn decisive_error_permille(&self) -> Option<u64> {
        permille(self.decisive_errors(), self.decisive_words)
    }

    /// Decisive words dropped, in thousandths of the decisive words said.
    #[must_use]
    pub fn decisive_deletion_permille(&self) -> Option<u64> {
        permille(self.decisive_deletions, self.decisive_words)
    }
}

/// One word in the form it is compared in, and whether it is decisive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its compared form: lower case, no punctuation around it, the first word of its group of
    /// equivalents.
    pub form: String,
    /// Whether changing it changes the meaning.
    pub decisive: bool,
}

/// The words of a text as the language compares them. Words that are nothing but punctuation
/// are left out. A word is decisive when its normal form or its compared form is.
#[must_use]
pub fn compared_words(language: &Language, text: &str) -> Vec<Word> {
    text.split_whitespace()
        .map(|word| (word, language.compared_form(word)))
        .filter(|(_, form)| !form.is_empty())
        .map(|(word, form)| Word {
            decisive: language.is_decisive(word) || language.is_decisive(&form),
            form,
        })
        .collect()
}

/// Scores one hearing of a clip against what was said in it.
///
/// ```
/// use shruti_bench::score::score;
/// use shruti_core::{LanguageDraft, Script};
/// let mut draft = LanguageDraft::new("en", &[Script::Latin]);
/// draft.decisive = vec!["not".into()];
/// let language = shruti_bench::language(&draft).expect("a valid language");
/// let counts = score(&language, "The valve is not open.", "the valve is open");
/// assert_eq!((counts.deletions, counts.decisive_deletions), (1, 1));
/// ```
#[must_use]
pub fn score(language: &Language, said: &str, heard: &str) -> Counts {
    let said = compared_words(language, said);
    let heard = compared_words(language, heard);
    let said_forms: Vec<String> = said.iter().map(|word| word.form.clone()).collect();
    let heard_forms: Vec<String> = heard.iter().map(|word| word.form.clone()).collect();
    let mut counts = Counts {
        reference_words: length(said.len()),
        decisive_words: length(said.iter().filter(|word| word.decisive).count()),
        ..Counts::default()
    };
    for edit in align(&said_forms, &heard_forms) {
        count_edit(&mut counts, edit, &said, &heard);
    }
    counts
}

/// Counts what a hearing that failed costs: every word said was lost.
#[must_use]
pub fn score_lost(language: &Language, said: &str) -> Counts {
    score(language, said, "")
}

/// Counts one edit.
fn count_edit(counts: &mut Counts, edit: Edit, said: &[Word], heard: &[Word]) {
    let decisive_said = |at: usize| said.get(at).is_some_and(|word| word.decisive);
    let decisive_heard = |at: usize| heard.get(at).is_some_and(|word| word.decisive);
    match edit {
        Edit::Same { .. } => {}
        Edit::Substituted { reference, heard } => {
            counts.substitutions = counts.substitutions.saturating_add(1);
            let decisive = decisive_said(reference) || decisive_heard(heard);
            counts.decisive_substitutions = counts
                .decisive_substitutions
                .saturating_add(u64::from(decisive));
        }
        Edit::Deleted { reference } => {
            counts.deletions = counts.deletions.saturating_add(1);
            let decisive = u64::from(decisive_said(reference));
            counts.decisive_deletions = counts.decisive_deletions.saturating_add(decisive);
        }
        Edit::Inserted { heard } => {
            counts.insertions = counts.insertions.saturating_add(1);
            let decisive = u64::from(decisive_heard(heard));
            counts.decisive_insertions = counts.decisive_insertions.saturating_add(decisive);
        }
    }
}

/// `part` per `whole` in thousandths, rounded down; None when `whole` is 0.
fn permille(part: u64, whole: u64) -> Option<u64> {
    part.saturating_mul(1_000).checked_div(whole)
}

/// A list length as a count.
fn length(words: usize) -> u64 {
    u64::try_from(words).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use shruti_core::{LanguageDraft, Script};

    fn english() -> Language {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.decisive = ["left", "right", "not", "no"].map(String::from).to_vec();
        draft.equivalents = vec![
            vec!["18".into(), "eighteen".into()],
            vec!["left".into(), "l".into()],
        ];
        crate::language(&draft).unwrap()
    }

    // covers: REQ-BENCH-003
    #[test]
    fn case_punctuation_and_equivalents_are_not_errors() {
        let counts = score(
            &english(),
            "Turn LEFT, at gate 18.",
            "turn l at gate eighteen",
        );
        assert_eq!(counts.errors(), 0);
        assert_eq!(counts.reference_words, 5);
        assert_eq!(counts.decisive_words, 2, "left and 18");
    }

    // covers: REQ-BENCH-003
    #[test]
    fn words_of_punctuation_alone_are_left_out() {
        let counts = score(&english(), "open the lid - now", "open the lid now");
        assert_eq!(counts.reference_words, 4);
        assert_eq!(counts.errors(), 0);
    }

    // covers: REQ-BENCH-002, REQ-BENCH-004
    #[test]
    fn a_dropped_not_is_a_decisive_deletion() {
        let counts = score(&english(), "the valve is not open", "the valve is open");
        assert_eq!(
            (counts.substitutions, counts.deletions, counts.insertions),
            (0, 1, 0)
        );
        assert_eq!(counts.decisive_deletions, 1);
        assert_eq!(counts.decisive_errors(), 1);
        assert_eq!(counts.word_error_permille(), Some(200));
        assert_eq!(counts.decisive_error_permille(), Some(1_000));
        assert_eq!(counts.decisive_deletion_permille(), Some(1_000));
    }

    // covers: REQ-BENCH-002, REQ-BENCH-004
    #[test]
    fn a_swapped_side_is_a_decisive_substitution() {
        let counts = score(&english(), "take the left box", "take the right box");
        assert_eq!(counts.substitutions, 1);
        assert_eq!(counts.decisive_substitutions, 1);
        assert_eq!(counts.decisive_deletions, 0);
        assert_eq!(counts.word_error_permille(), Some(250));
    }

    // covers: REQ-BENCH-004
    #[test]
    fn a_changed_number_is_decisive_and_a_plain_word_is_not() {
        let numbers = score(&english(), "row 15 of the list", "row 50 of the list");
        assert_eq!(numbers.decisive_substitutions, 1);
        let plain = score(&english(), "row 15 of the list", "row 15 of a list");
        assert_eq!((plain.substitutions, plain.decisive_substitutions), (1, 0));
    }

    // covers: REQ-BENCH-002, REQ-BENCH-004
    #[test]
    fn an_inserted_negation_is_a_decisive_insertion() {
        let counts = score(&english(), "the lid is closed", "the lid is not closed");
        assert_eq!((counts.insertions, counts.decisive_insertions), (1, 1));
        assert_eq!(counts.decisive_words, 0);
        assert_eq!(
            counts.decisive_error_permille(),
            None,
            "no decisive word was said"
        );
    }

    // covers: REQ-BENCH-005
    #[test]
    fn a_lost_hearing_deletes_every_word() {
        let counts = score_lost(&english(), "not the left one");
        assert_eq!(counts.deletions, 4);
        assert_eq!(counts.decisive_deletions, 2);
    }

    // covers: REQ-BENCH-002
    #[test]
    fn insertions_can_take_the_rate_past_one_thousand() {
        let counts = score(&english(), "stop", "please stop now right away");
        assert_eq!(counts.insertions, 4);
        assert_eq!(counts.word_error_permille(), Some(4_000));
    }

    #[test]
    fn counts_add_up() {
        let mut total = Counts::default();
        total.add(&score(
            &english(),
            "the valve is not open",
            "the valve is open",
        ));
        total.add(&score(
            &english(),
            "take the left box",
            "take the right box",
        ));
        assert_eq!(total.reference_words, 9);
        assert_eq!(total.errors(), 2);
        assert_eq!(total.decisive_errors(), 2);
    }
}
