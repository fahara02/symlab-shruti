//! Comparing two hearings of one part. The words are aligned by their longest common sequence;
//! where they differ in a decisive word (a side, a negation, a number), the person is asked
//! (guarantee 10). Repeated words are compared as they stand: people do say "no no".

use crate::base::spoken::Spoken;
use crate::model::form::Rule;
use crate::model::language::Language;
use crate::model::language::normal_form;
use crate::model::question::QuestionKind;
use crate::model::spelling::folded;
use crate::model::words::{WordRange, words_of};
use crate::placement::rules;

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
        .filter(|(mine, theirs)| {
            let (one, other) = (slice(&first_words, *mine), slice(&second_words, *theirs));
            one.is_empty()
                || other.is_empty()
                || quantity(one, language) != quantity(other, language)
        })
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

/// Words as the quantity they say, to compare two writings of one number: digits of every
/// script as ASCII digits, a number glued to its unit apart from it ("12mm"), spoken number
/// words as their value by the number rule ("twenty five" as "25"), and unit words as the
/// language writes them ("millimetres" as "mm"). Two hearings that say the same quantity in
/// other words raise no question; a quantity that differs still does.
fn quantity(words: &[&str], language: &Language) -> Vec<String> {
    let pieces = unglued(words);
    let spoken = |word: &str| {
        language.number_value(word).is_some()
            || language.is_number_joiner(word)
            || language.is_decimal_point(word)
    };
    let mut out: Vec<String> = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    for piece in &pieces {
        if spoken(piece) {
            run.push(piece);
            continue;
        }
        spoken_number(&mut run, &mut out, language);
        let unit = language.unit(piece).map(normal_form);
        out.push(unit.unwrap_or_else(|| piece.clone()));
    }
    spoken_number(&mut run, &mut out, language);
    out
}

/// Words in one spelling, a number glued to its unit written apart from it ("12mm").
fn unglued(words: &[&str]) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    for word in words {
        let normal = normal_form(&folded(word));
        let digits_end = normal
            .char_indices()
            .find(|(_, letter)| !letter.is_ascii_digit() && *letter != '.')
            .map_or(normal.len(), |(at, _)| at);
        let (number, rest) = normal.split_at_checked(digits_end).unwrap_or((&normal, ""));
        if !number.is_empty() && !rest.is_empty() && rest.chars().all(char::is_alphabetic) {
            pieces.push(number.to_owned());
            pieces.push(rest.to_owned());
        } else {
            pieces.push(normal);
        }
    }
    pieces
}

/// Moves a run of spoken number words to `out` as its value, or as they are when they make no
/// number.
fn spoken_number(run: &mut Vec<&str>, out: &mut Vec<String>, language: &Language) {
    if run.is_empty() {
        return;
    }
    match rules::apply(Rule::Number, run, language) {
        Some(value) => out.push(normal_form(&folded(&value))),
        None => out.extend(run.iter().map(|word| (*word).to_owned())),
    }
    run.clear();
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

    fn with_numbers() -> Language {
        let mut draft = LanguageDraft::new("en", &[Script::Latin]);
        draft.decisive = vec!["left".to_owned(), "right".to_owned(), "no".to_owned()];
        let numbers = [("two", 2), ("five", 5), ("twelve", 12), ("twenty", 20)];
        draft.number_words = numbers
            .map(|(word, value)| (word.to_owned(), value))
            .to_vec();
        draft.units = vec![("millimetres".to_owned(), "mm".to_owned())];
        draft.decimal_points = vec!["point".to_owned()];
        Language::check(&draft, &mut Vec::new())
    }

    // covers: REQ-DOUBT-015
    #[test]
    fn one_quantity_written_two_ways_raises_nothing() {
        let language = with_numbers();
        // A spoken number of two words against its digits.
        assert!(disputes("a crack of twenty five mm", "a crack of 25 mm", &language).is_empty());
        // A number glued to its unit against the two apart, and the unit spoken.
        assert!(disputes("a crack of 12mm", "a crack of 12 mm", &language).is_empty());
        assert!(disputes("a crack of 12 millimetres", "a crack of 12mm", &language).is_empty());
        // A decimal spoken against its digits.
        assert!(disputes("twelve point five mm", "12.5 mm", &language).is_empty());
    }

    // covers: REQ-DOUBT-015
    #[test]
    fn a_quantity_that_differs_or_a_word_heard_as_a_number_is_still_asked() {
        let language = with_numbers();
        assert_eq!(disputes("twenty five mm", "25 mm", &language).len(), 0);
        assert_eq!(disputes("twenty five mm", "26 mm", &language).len(), 1);
        assert_eq!(disputes("five five mm", "55 mm", &language).len(), 1);
        assert_eq!(
            disputes("a crack of 12mm", "a crack of 12 m", &language).len(),
            1
        );
        // "to" and "2" sound alike and mean different things: the mark is right.
        assert_eq!(
            disputes("from left to right", "from left 2 right", &language).len(),
            1
        );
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
