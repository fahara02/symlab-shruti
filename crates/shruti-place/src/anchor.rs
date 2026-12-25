//! Anchoring a model's answer to the heard words. A placement model is asked to copy values word
//! for word; this finds each value in the words a placer may place, whole words, in spoken order,
//! and turns it into spans. A value that cannot be found is dropped and counted, never written:
//! the model can choose words, not make them (guarantee 8). Words no value took are shown as not
//! placed.
//!
//! Matching is strict: a heard word matches a value's word only when the two are equal apart
//! from case and the punctuation that ends a sentence or a clause (`. , ; : ! ?`) at their end.
//! So "-5" never matches "5", nor "5%", "$5" or "5°": a sign or a unit is part of the value. When
//! more than one free run of words could be the value, the first is taken and shown to confirm;
//! the anchor never picks one silently.

use shruti_core::{Board, Certainty, FieldId, Place, Proposal, ProposedItem, Source};

use crate::assemble::spans_of;
use crate::words::{Word, free_words};

/// One value a model put in a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    /// The field.
    pub field: FieldId,
    /// The row, for a field of a group; 0 otherwise.
    pub row: u32,
    /// The words, as the model copied them.
    pub text: String,
    /// The model was unsure.
    pub unsure: bool,
}

/// A model's answer, anchored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchored {
    /// The proposal for the core to check.
    pub proposal: Proposal,
    /// Positions of the values that were not found in what was heard.
    pub dropped: Vec<usize>,
}

/// Anchors values to the heard words of a board.
#[must_use]
pub fn anchor(board: &Board, values: &[Value]) -> Anchored {
    let words = free_words(board);
    let keys: Vec<String> = words
        .iter()
        .map(|word| strict_form(heard_text(board, word.source, word.index)))
        .collect();
    let mut used = vec![false; words.len()];
    let mut items = Vec::new();
    let mut dropped = Vec::new();
    for (position, value) in values.iter().enumerate() {
        match find(&keys, &used, value) {
            Some(Found { start, end, more }) => {
                used.get_mut(start..end)
                    .into_iter()
                    .for_each(|taken| taken.fill(true));
                let found = words.get(start..end).unwrap_or(&[]);
                items.push(item_for(value, found, more));
            }
            None => dropped.push(position),
        }
    }
    items.extend(leftovers(&words, &used));
    items.retain(|item| !item.spans.is_empty());
    Anchored {
        proposal: Proposal {
            forms: Vec::new(),
            items,
        },
        dropped,
    }
}

/// Where a value was found, and whether another free run could have been it.
struct Found {
    start: usize,
    end: usize,
    more: bool,
}

/// Characters that may end a word without changing what it says: the end of a sentence or a
/// clause, the danda and double danda included. Anything else at either end (a sign, a unit, a
/// currency) is part of the word.
const CLOSING: [char; 8] = ['.', ',', ';', ':', '!', '?', '\u{0964}', '\u{0965}'];

/// A word as anchoring compares it: in lower case, without closing punctuation at its end.
fn strict_form(word: &str) -> String {
    word.trim_end_matches(CLOSING).to_lowercase()
}

/// The text of a heard word, as the recogniser wrote it.
fn heard_text(board: &Board, source: Source, index: u32) -> &str {
    let text = board.sources.get(source);
    let word = text.and_then(|text| text.words.get(usize::try_from(index).ok()?));
    word.map_or("", |word| word.as_str())
}

/// The first unused run of words that is the value, word for word in strict form, and whether a
/// second free run is the value too.
fn find(keys: &[String], used: &[bool], value: &Value) -> Option<Found> {
    let wanted: Vec<String> = value
        .text
        .split_whitespace()
        .map(strict_form)
        .filter(|word| !word.is_empty())
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let last_start = keys.len().checked_sub(wanted.len())?;
    let mut matches = (0..=last_start)
        .map(|start| (start, start.saturating_add(wanted.len())))
        .filter(|(start, end)| {
            let free = used
                .get(*start..*end)
                .is_some_and(|taken| taken.iter().all(|t| !t));
            free && keys.get(*start..*end) == Some(wanted.as_slice())
        });
    let (start, end) = matches.next()?;
    let more = matches.next().is_some();
    Some(Found { start, end, more })
}

/// The item for a found value; to confirm when the model was unsure or the value stood in more
/// than one place.
fn item_for(value: &Value, words: &[Word], ambiguous: bool) -> ProposedItem {
    let certainty = if value.unsure || ambiguous {
        Certainty::ToConfirm
    } else {
        Certainty::Certain
    };
    let place = Place::Field {
        field: value.field.clone(),
        row: value.row,
    };
    ProposedItem {
        keep: None,
        place,
        certainty,
        spans: spans_of(words),
    }
}

/// Words no value took, as not placed items, one for each run of untaken words.
fn leftovers(words: &[Word], used: &[bool]) -> Vec<ProposedItem> {
    let mut items = Vec::new();
    let mut run: Vec<Word> = Vec::new();
    for (word, taken) in words.iter().zip(used) {
        if *taken {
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
