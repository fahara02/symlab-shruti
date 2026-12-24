//! Turning the model's choices into a proposal. A choice names heard words by their numbers in
//! the question, first and last included; the proposal's spans are built from those numbers
//! alone, never by looking the text up. A choice is refused, dropped and counted, when:
//!
//! - its numbers are out of range or backwards;
//! - one of its words was taken by an earlier choice, or is held by an open question (the
//!   person's own words are never numbered);
//! - its text is not the heard words it names: word for word, each word byte for byte apart
//!   from case (so `-5` is not `5`, and `No.` is not `no`); the spaces between words do not
//!   count.
//!
//! A choice the model was unsure of is proposed to confirm. Words no choice took are proposed
//! as not placed, one item for each run.

use std::ops::Range;

use shruti_core::{Board, Certainty, Place, Proposal, ProposedItem, Span, WordRange};
use shruti_place::Word;

use crate::answer::Choice;
use crate::question::{heard_word, in_question};

/// A proposal made from the model's choices, and how many choices were refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    /// The proposal for the core to check.
    pub(crate) proposal: Proposal,
    /// Choices refused and dropped.
    pub(crate) dropped: u32,
}

/// The proposal for `choices`, made over `words`: the free words numbered in the question, in
/// the same order.
pub(crate) fn chosen(board: &Board, words: &[Word], choices: &[Choice]) -> Chosen {
    let mut taken = vec![false; words.len()];
    let mut items = Vec::new();
    let mut dropped: u32 = 0;
    for choice in choices {
        match range_of(board, words, &taken, choice) {
            Some(range) => {
                taken
                    .get_mut(range.clone())
                    .into_iter()
                    .for_each(|marks| marks.fill(true));
                items.push(item_for(choice, words.get(range).unwrap_or(&[])));
            }
            None => dropped = dropped.saturating_add(1),
        }
    }
    items.extend(leftovers(words, &taken));
    Chosen {
        proposal: Proposal {
            items,
            forms: Vec::new(),
        },
        dropped,
    }
}

/// The positions of the words a choice takes, when it may take them.
fn range_of(
    board: &Board,
    words: &[Word],
    taken: &[bool],
    choice: &Choice,
) -> Option<Range<usize>> {
    let start = usize::try_from(choice.from.checked_sub(1)?).ok()?;
    let end = usize::try_from(choice.to).ok()?;
    if start >= end {
        return None;
    }
    let named = words.get(start..end)?;
    let free = taken.get(start..end)?.iter().all(|mark| !mark);
    let open = named.iter().all(|word| !in_question(board, word));
    (free && open && same_words(board, named, &choice.text)).then_some(start..end)
}

/// True when `text` is the heard words, word for word, each byte for byte apart from case.
fn same_words(board: &Board, named: &[Word], text: &str) -> bool {
    let given: Vec<&str> = text.split_whitespace().collect();
    given.len() == named.len()
        && named.iter().zip(given).all(|(word, copied)| {
            heard_word(board, word)
                .is_some_and(|heard| heard.to_lowercase() == copied.to_lowercase())
        })
}

/// The item for a choice that took `words`.
fn item_for(choice: &Choice, words: &[Word]) -> ProposedItem {
    let certainty = if choice.unsure {
        Certainty::ToConfirm
    } else {
        Certainty::Certain
    };
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: choice.field.clone(),
            row: choice.row,
        },
        certainty,
        spans: spans_of(words),
    }
}

/// Words no choice took, as not placed items, one for each run of untaken words.
fn leftovers(words: &[Word], taken: &[bool]) -> Vec<ProposedItem> {
    let mut items = Vec::new();
    let mut run: Vec<Word> = Vec::new();
    for (word, mark) in words.iter().zip(taken) {
        if *mark {
            items.extend(not_placed(&mut run));
        } else {
            run.push(word.clone());
        }
    }
    items.extend(not_placed(&mut run));
    items
}

/// A not placed item for a run of words, emptying the run.
fn not_placed(run: &mut Vec<Word>) -> Option<ProposedItem> {
    if run.is_empty() {
        return None;
    }
    let spans = spans_of(run);
    run.clear();
    Some(ProposedItem {
        keep: None,
        place: Place::NotPlaced,
        certainty: Certainty::Certain,
        spans,
    })
}

/// The spans of words in spoken order, joining words that follow each other in one source.
fn spans_of(words: &[Word]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    for word in words {
        let next = word.index.saturating_add(1);
        match spans.last_mut() {
            Some(last) if last.source == word.source && last.words.end == word.index => {
                last.words.end = next;
            }
            Some(_) | None => spans.push(Span {
                source: word.source,
                words: WordRange {
                    start: word.index,
                    end: next,
                },
            }),
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{FieldId, PartNo, Question, QuestionId, QuestionKind, Source, Spoken};
    use shruti_place::free_words;

    fn board(phrases: &[&str]) -> Board {
        let mut board = Board::default();
        for (part, text) in (0_u32..).zip(phrases) {
            board.add_phrase(PartNo(part), &Spoken::new((*text).to_owned()), false);
        }
        board
    }

    fn choice(from: u64, to: u64, text: &str, unsure: bool) -> Choice {
        Choice {
            field: FieldId("comments".to_owned()),
            row: 0,
            from,
            to,
            text: text.to_owned(),
            unsure,
        }
    }

    fn make(board: &Board, choices: &[Choice]) -> Chosen {
        chosen(board, &free_words(board), choices)
    }

    /// The (field or "not placed", first word, end word, certainty) of each item.
    fn items(chosen: &Chosen) -> Vec<(String, u32, u32, Certainty)> {
        let place = |place: &Place| match place {
            Place::Field { field, .. } => field.0.clone(),
            Place::NotPlaced | Place::Instruction => "not placed".to_owned(),
        };
        let range = |item: &ProposedItem| {
            let first = item.spans.first().map_or(0, |span| span.words.start);
            let last = item.spans.last().map_or(0, |span| span.words.end);
            (first, last)
        };
        chosen
            .proposal
            .items
            .iter()
            .map(|item| {
                (
                    place(&item.place),
                    range(item).0,
                    range(item).1,
                    item.certainty,
                )
            })
            .collect()
    }

    // covers: REQ-AIPLACE-002
    #[test]
    fn the_spans_come_from_the_numbers_and_the_text_only_checks_them() {
        let board = board(&["level -5 today"]);
        let made = make(&board, &[choice(2, 2, "-5", false)]);
        assert_eq!(made.dropped, 0);
        let expected = [
            ("comments".to_owned(), 1, 2, Certainty::Certain),
            ("not placed".to_owned(), 0, 1, Certainty::Certain),
            ("not placed".to_owned(), 2, 3, Certainty::Certain),
        ];
        assert_eq!(items(&made), expected);
    }

    // covers: REQ-AIPLACE-002
    #[test]
    fn a_heard_minus_five_copied_as_five_is_refused() {
        let board = board(&["level -5 today"]);
        for wrong in ["5", "- 5", "−5", "-5."] {
            let made = make(&board, &[choice(2, 2, wrong, false)]);
            assert_eq!(made.dropped, 1, "{wrong}");
            let expected = [("not placed".to_owned(), 0, 3, Certainty::Certain)];
            assert_eq!(items(&made), expected, "{wrong}");
        }
        let heard_five = board_with_five();
        assert_eq!(make(&heard_five, &[choice(2, 2, "-5", false)]).dropped, 1);
    }

    fn board_with_five() -> Board {
        board(&["level 5 today"])
    }

    // covers: REQ-AIPLACE-002
    #[test]
    fn a_heard_no_with_its_stop_must_be_copied_with_it_case_aside() {
        let board = board(&["No. water seen"]);
        assert_eq!(make(&board, &[choice(1, 1, "no", false)]).dropped, 1);
        assert_eq!(make(&board, &[choice(1, 1, "No", false)]).dropped, 1);
        let made = make(&board, &[choice(1, 3, "NO.  Water SEEN", true)]);
        assert_eq!(made.dropped, 0);
        let expected = [("comments".to_owned(), 0, 3, Certainty::ToConfirm)];
        assert_eq!(items(&made), expected);
    }

    // covers: REQ-AIPLACE-002
    #[test]
    fn numbers_out_of_range_backwards_or_taken_are_refused() {
        let board = board(&["there is no water"]);
        for wrong in [
            choice(0, 1, "there", false),
            choice(5, 5, "water", false),
            choice(4, 5, "water", false),
            choice(3, 2, "no is", false),
            choice(1, 2, "is no", false),
            choice(u64::MAX, u64::MAX, "water", false),
        ] {
            assert_eq!(
                make(&board, std::slice::from_ref(&wrong)).dropped,
                1,
                "{wrong:?}"
            );
        }
        let twice = [
            choice(1, 4, "there is no water", false),
            choice(3, 4, "no water", false),
        ];
        let made = make(&board, &twice);
        assert_eq!(made.dropped, 1);
        assert_eq!(
            items(&made),
            [("comments".to_owned(), 0, 4, Certainty::Certain)]
        );
    }

    // covers: REQ-AIPLACE-002
    #[test]
    fn words_held_by_an_open_question_are_refused() {
        let mut board = board(&["water on the left"]);
        let question = Question {
            id: QuestionId(0),
            kind: QuestionKind::HeardDifferently,
            part: PartNo(0),
            words: WordRange { start: 3, end: 4 },
            options: vec![
                Spoken::new("left".to_owned()),
                Spoken::new("right".to_owned()),
            ],
            recommended: None,
        };
        let _none = board.questions.insert(QuestionId(0), question);
        assert_eq!(make(&board, &[choice(4, 4, "left", false)]).dropped, 1);
        assert_eq!(
            make(&board, &[choice(1, 4, "water on the left", false)]).dropped,
            1
        );
        let made = make(&board, &[choice(1, 1, "water", false)]);
        assert_eq!(made.dropped, 0);
        let source = made
            .proposal
            .items
            .first()
            .and_then(|item| item.spans.first());
        assert_eq!(
            source.map(|span| span.source),
            Some(Source::Part(PartNo(0)))
        );
    }
}
