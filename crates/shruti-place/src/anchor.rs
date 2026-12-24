//! Anchoring a model's answer to the heard words. A placement model is asked to copy values word
//! for word; this finds each value in the words a placer may place, whole words, in spoken order,
//! first unused occurrence first, and turns it into spans. A value that cannot be found is
//! dropped and counted, never written: the model can choose words, not make them (guarantee 8).
//! Words no value took are shown as not placed.

use shruti_core::{Board, Certainty, FieldId, Place, Proposal, ProposedItem, normal_form};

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
    let mut used = vec![false; words.len()];
    let mut items = Vec::new();
    let mut dropped = Vec::new();
    for (position, value) in values.iter().enumerate() {
        match find(&words, &used, value) {
            Some((start, end)) => {
                used.get_mut(start..end)
                    .into_iter()
                    .for_each(|taken| taken.fill(true));
                items.push(item_for(value, words.get(start..end).unwrap_or(&[])));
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

/// The first unused run of words that is the value, word for word in normal form.
fn find(words: &[Word], used: &[bool], value: &Value) -> Option<(usize, usize)> {
    let wanted: Vec<String> = value
        .text
        .split_whitespace()
        .map(normal_form)
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let last_start = words.len().checked_sub(wanted.len())?;
    (0..=last_start)
        .map(|start| (start, start.saturating_add(wanted.len())))
        .find(|(start, end)| {
            let window = words.get(*start..*end).unwrap_or(&[]);
            let free = used
                .get(*start..*end)
                .is_some_and(|taken| taken.iter().all(|t| !t));
            free && window
                .iter()
                .map(|word| word.normal.as_str())
                .eq(wanted.iter().map(String::as_str))
        })
}

/// The item for a found value.
fn item_for(value: &Value, words: &[Word]) -> ProposedItem {
    let certainty = if value.unsure {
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
