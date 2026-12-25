//! Comparing two hearings of one part. The words are aligned by their longest common sequence;
//! where they differ in a decisive word (a side, a negation, a number), the person is asked
//! (guarantee 10). Repeated words are compared as they stand: people do say "no no".

use crate::base::spoken::Spoken;
use crate::model::language::Language;
use crate::model::question::QuestionKind;
use crate::model::words::{WordRange, words_of};

/// A difference between the hearings that changes the meaning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dispute {
    /// How they differ.
    pub kind: QuestionKind,
    /// The words of the first hearing; empty when only the second has words here.
    pub words: WordRange,
    /// What the second hearing wrote here.
    pub second: Spoken,
    /// The option two of three hearings agree on, once a third hearing was compared.
    pub recommended: Option<u32>,
}

/// A stretch where the hearings differ: words of the first, words of the second.
type Stretch = (WordRange, WordRange);

/// The decisive differences between two hearings, in order.
#[must_use]
pub fn disputes(first: &str, second: &str, language: &Language) -> Vec<Dispute> {
    let first_words = words_of(first);
    let second_words = words_of(second);
    let first_normal: Vec<String> = first_words
        .iter()
        .map(|word| language.compared_form(word))
        .collect();
    let second_normal: Vec<String> = second_words
        .iter()
        .map(|word| language.compared_form(word))
        .collect();
    let stretches = differing_stretches(&first_normal, &second_normal);
    let decisive = |words: &[&str], range: WordRange| {
        slice(words, range)
            .iter()
            .any(|word| language.is_decisive(word))
    };
    stretches
        .into_iter()
        .filter(|(mine, theirs)| decisive(&first_words, *mine) || decisive(&second_words, *theirs))
        .map(|(mine, theirs)| Dispute {
            kind: kind_of(mine, theirs),
            words: mine,
            second: Spoken::new(language.with_digits(&slice(&second_words, theirs).join(" "))),
            recommended: None,
        })
        .collect()
}

/// The option of a dispute that a third hearing agrees with: 0 when it reads the first
/// hearing's words there, 1 when it reads the second's, `None` when it reads something else.
/// Words are compared in their compared form, so equivalents agree.
#[must_use]
pub fn recommend(first: &str, dispute: &Dispute, third: &str, language: &Language) -> Option<u32> {
    let compared = |text: &str| -> Vec<String> {
        let words = words_of(text);
        words
            .iter()
            .map(|word| language.compared_form(word))
            .collect()
    };
    let (first_words, third_words) = (compared(first), compared(third));
    let stretches = differing_stretches(&first_words, &third_words);
    let mine = dispute.words;
    if !stretches.iter().any(|(theirs, _)| touches(*theirs, mine)) {
        return Some(0);
    }
    let second = compared(dispute.second.as_str());
    let agrees_with_second = stretches.iter().any(|(at_first, at_third)| {
        let (start, end) = (index(at_third.start), index(at_third.end));
        *at_first == mine && third_words.get(start..end) == Some(second.as_slice())
    });
    agrees_with_second.then_some(1)
}

/// True when a stretch where the first and third hearings differ meets the dispute's words:
/// overlaps them, or, for words only the second hearing had, stands at their place.
fn touches(stretch: WordRange, mine: WordRange) -> bool {
    if mine.is_empty() {
        let inserted_here = stretch.is_empty() && stretch.start == mine.start;
        return inserted_here || (stretch.start < mine.start && stretch.end > mine.start);
    }
    if stretch.is_empty() {
        return stretch.start > mine.start && stretch.start < mine.end;
    }
    stretch.start < mine.end && stretch.end > mine.start
}

/// A word position as an index.
fn index(position: u32) -> usize {
    usize::try_from(position).unwrap_or(usize::MAX)
}

/// The kind of question a stretch raises.
fn kind_of(mine: WordRange, theirs: WordRange) -> QuestionKind {
    if mine.is_empty() || theirs.is_empty() {
        return QuestionKind::HeardOnce;
    }
    QuestionKind::HeardDifferently
}

/// The words of a range.
fn slice<'a>(words: &'a [&'a str], range: WordRange) -> &'a [&'a str] {
    let start = usize::try_from(range.start).unwrap_or(usize::MAX);
    let end = usize::try_from(range.end).unwrap_or(usize::MAX);
    words.get(start..end).unwrap_or(&[])
}

/// The stretches where two word lists differ, from a table of common sequence lengths.
fn differing_stretches(first: &[String], second: &[String]) -> Vec<Stretch> {
    let table = CommonTable::build(first, second);
    let mut stretches = Vec::new();
    let mut open: Option<(usize, usize, usize, usize)> = None;
    let (mut row, mut column) = (0, 0);
    let steps = first.len().saturating_add(second.len());
    for _ in 0..=steps {
        let step = table.step(first, second, (row, column));
        match step {
            Walk::Same => {
                close(&mut open, (row, column), &mut stretches);
                row = row.saturating_add(1);
                column = column.saturating_add(1);
            }
            Walk::SkipFirst | Walk::SkipSecond => {
                let _open = open.get_or_insert((row, column, row, column));
                if step == Walk::SkipFirst {
                    row = row.saturating_add(1)
                } else {
                    column = column.saturating_add(1)
                }
            }
            Walk::End => break,
        }
    }
    close(&mut open, (row, column), &mut stretches);
    stretches
}

/// Ends an open stretch at `(row, column)`.
fn close(
    open: &mut Option<(usize, usize, usize, usize)>,
    at: (usize, usize),
    into: &mut Vec<Stretch>,
) {
    if let Some((row, column, _, _)) = open.take() {
        let range = |from: usize, to: usize| WordRange {
            start: u32::try_from(from).unwrap_or(u32::MAX),
            end: u32::try_from(to).unwrap_or(u32::MAX),
        };
        into.push((range(row, at.0), range(column, at.1)));
    }
}

/// One move of the walk through the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walk {
    /// Both words are the same.
    Same,
    /// The first list's word is not in the common sequence.
    SkipFirst,
    /// The second list's word is not in the common sequence.
    SkipSecond,
    /// Both lists are walked.
    End,
}

/// Lengths of the longest common sequence of every pair of suffixes, in one flat table.
struct CommonTable {
    cells: Vec<u16>,
    width: usize,
}

impl CommonTable {
    /// Fills the table from the ends of both lists.
    fn build(first: &[String], second: &[String]) -> CommonTable {
        let width = second.len().saturating_add(1);
        let size = first.len().saturating_add(1).saturating_mul(width);
        let mut table = CommonTable {
            cells: vec![0; size],
            width,
        };
        for row in (0..first.len()).rev() {
            for column in (0..second.len()).rev() {
                let value = if first.get(row) == second.get(column) {
                    table
                        .at(row.saturating_add(1), column.saturating_add(1))
                        .saturating_add(1)
                } else {
                    table
                        .at(row.saturating_add(1), column)
                        .max(table.at(row, column.saturating_add(1)))
                };
                table.set(row, column, value);
            }
        }
        table
    }

    /// The next move from `(row, column)`. Ties prefer skipping the first list's word.
    fn step(&self, first: &[String], second: &[String], (row, column): (usize, usize)) -> Walk {
        let first_left = row < first.len();
        let second_left = column < second.len();
        if !first_left && !second_left {
            return Walk::End;
        }
        if first_left && second_left && first.get(row) == second.get(column) {
            return Walk::Same;
        }
        if !second_left {
            return Walk::SkipFirst;
        }
        if !first_left {
            return Walk::SkipSecond;
        }
        let down = self.at(row.saturating_add(1), column);
        let right = self.at(row, column.saturating_add(1));
        if down >= right {
            Walk::SkipFirst
        } else {
            Walk::SkipSecond
        }
    }

    /// The cell at `(row, column)`, or 0 outside the table.
    fn at(&self, row: usize, column: usize) -> u16 {
        let index = row.saturating_mul(self.width).saturating_add(column);
        self.cells.get(index).copied().unwrap_or(0)
    }

    /// Sets the cell at `(row, column)`.
    fn set(&mut self, row: usize, column: usize, value: u16) {
        let index = row.saturating_mul(self.width).saturating_add(column);
        if let Some(cell) = self.cells.get_mut(index) {
            *cell = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::disputes;
    use crate::model::language::{Language, LanguageDraft};
    use crate::model::question::QuestionKind;
    use crate::model::script::Script;

    fn english() -> Language {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.decisive = vec!["left".to_owned(), "right".to_owned(), "no".to_owned()];
        Language::check(&draft, &mut Vec::new())
    }

    // covers: REQ-DOUBT-002
    #[test]
    fn a_changed_side_is_a_dispute() {
        let found = disputes(
            "rust in the left door",
            "rust in the right door",
            &english(),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, QuestionKind::HeardDifferently);
        assert_eq!((found[0].words.start, found[0].words.end), (3, 4));
        assert_eq!(found[0].second.as_str(), "right");
    }

    #[test]
    fn a_dropped_negation_is_heard_once() {
        let found = disputes("there is water", "there is no water", &english());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, QuestionKind::HeardOnce);
        assert!(found[0].words.is_empty());
    }

    #[test]
    fn other_differences_raise_nothing() {
        assert!(disputes("a small dent", "a tiny dent", &english()).is_empty());
        assert!(disputes("no no water", "no no water", &english()).is_empty());
    }

    // covers: REQ-DOUBT-002
    #[test]
    fn equivalent_forms_raise_nothing() {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.decisive = vec!["left".to_owned()];
        draft.equivalents = vec![
            vec!["18".to_owned(), "eighteen".to_owned()],
            vec!["left".to_owned(), "l".to_owned()],
        ];
        let language = Language::check(&draft, &mut Vec::new());
        assert!(
            disputes(
                "size 18 mm on the left",
                "size eighteen mm on the L",
                &language
            )
            .is_empty()
        );
        assert_eq!(disputes("size 18 mm", "size 19 mm", &language).len(), 1);
    }

    #[test]
    fn numbers_are_decisive() {
        assert_eq!(disputes("size 12 mm", "size 15 mm", &english()).len(), 1);
    }
}
