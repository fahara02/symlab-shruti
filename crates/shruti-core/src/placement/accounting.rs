//! Word accounting (guarantee 7). Every heard word is in exactly one place: an item in a field,
//! an item not placed, an open question, the person's hands, or nowhere because it was withdrawn
//! or replaced. Words in none of these are "not placed" and are counted as such. The core runs
//! this check after every step that changes the board; a broken rule is an internal fault.

use std::collections::BTreeSet;

use crate::base::fault::{InternalFault, ensure};
use crate::model::item::{Item, Owner, Place};
use crate::placement::board::{Board, WordKey};
use crate::placement::sources::WordState;

/// How many words are where.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// In an engine's item in a field.
    pub in_fields: u64,
    /// In an engine's item shown as not placed.
    pub shown_not_placed: u64,
    /// In an engine's item of words said to steer the dictation, such as spoken headings.
    pub instructions: u64,
    /// In an item of the person's, or typed by them.
    pub persons: u64,
    /// Waiting in an open question.
    pub in_questions: u64,
    /// Not in any item: not placed.
    pub not_placed: u64,
    /// Taken out by an undo.
    pub withdrawn: u64,
    /// Replaced by an answer.
    pub replaced: u64,
}

impl Tally {
    /// All words counted.
    #[must_use]
    pub fn total(&self) -> u64 {
        [
            self.in_fields,
            self.shown_not_placed,
            self.instructions,
            self.persons,
            self.in_questions,
            self.not_placed,
            self.withdrawn,
            self.replaced,
        ]
        .iter()
        .fold(0, |sum, count| sum.saturating_add(*count))
    }
}

/// Counts every word, and checks that none is held twice and every item is made of real words.
///
/// A disputed word may stand in one item as heard; it is counted once, as in its question.
pub fn tally(board: &Board) -> Result<Tally, InternalFault> {
    let mut held: BTreeSet<WordKey> = BTreeSet::new();
    let mut tally = Tally::default();
    let (_, asked) = board.reserved_words();
    for item in board.items.iter() {
        check_item(board, item)?;
        for key in words_of_item(item) {
            ensure(held.insert(key), "word-counted-once")?;
            if asked.contains(&key) {
                tally.in_questions = tally.in_questions.saturating_add(1);
            } else {
                bump(&mut tally, item);
            }
        }
    }
    for key in asked {
        if held.insert(key) {
            tally.in_questions = tally.in_questions.saturating_add(1);
        }
    }
    count_the_rest(board, &held, &mut tally);
    Ok(tally)
}

/// Checks that an item's text is its spans' words and that the engine's items hold live words.
fn check_item(board: &Board, item: &Item) -> Result<(), InternalFault> {
    let text = board.sources.text_with_forms(&item.spans, &item.forms);
    ensure(
        text.as_deref() == Some(item.text.as_str()),
        "item-text-from-spans",
    )?;
    if item.owner == Owner::Person {
        return Ok(());
    }
    ensure(
        item.disputes == board.disputes_of(&item.spans),
        "item-names-its-disputes",
    )?;
    let shown_to_confirm = item.certainty == crate::model::item::Certainty::ToConfirm;
    ensure(
        item.disputes.is_empty() || shown_to_confirm,
        "disputed-items-to-confirm",
    )?;
    let live = words_of_item(item).all(|(source, word)| {
        board.sources.get(source).and_then(|text| text.state(word)) == Some(WordState::Live)
    });
    ensure(live, "engine-items-hold-live-words")
}

/// The words of an item.
fn words_of_item(item: &Item) -> impl Iterator<Item = WordKey> + '_ {
    item.spans
        .iter()
        .flat_map(|span| (span.words.start..span.words.end).map(move |word| (span.source, word)))
}

/// Counts one word of an item.
fn bump(tally: &mut Tally, item: &Item) {
    let counter = match (item.owner, &item.place) {
        (Owner::Person, _) => &mut tally.persons,
        (Owner::Engine, Place::NotPlaced) => &mut tally.shown_not_placed,
        (Owner::Engine, Place::Instruction) => &mut tally.instructions,
        (Owner::Engine, Place::Field { .. }) => &mut tally.in_fields,
    };
    *counter = counter.saturating_add(1);
}

/// Counts the words no item or question holds.
fn count_the_rest(board: &Board, held: &BTreeSet<WordKey>, tally: &mut Tally) {
    for (source, text) in board.sources.iter() {
        for (word, state) in (0_u32..).zip(&text.states) {
            if held.contains(&(*source, word)) {
                continue;
            }
            let counter = match (state, text.persons) {
                (_, true) => &mut tally.persons,
                (WordState::Withdrawn, false) => &mut tally.withdrawn,
                (WordState::Replaced, false) => &mut tally.replaced,
                (WordState::Live, false) => &mut tally.not_placed,
            };
            *counter = counter.saturating_add(1);
        }
    }
}
