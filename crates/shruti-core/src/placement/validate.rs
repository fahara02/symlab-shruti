//! Checking a proposed placement. It is taken as a whole or refused as a whole (guarantee 4);
//! every span must point at live words no one else holds (guarantees 7 to 9).

use std::collections::{BTreeMap, BTreeSet};

use crate::base::spoken::Spoken;
use crate::base::units::ItemId;
use crate::model::answer::{Proposal, ProposedItem};
use crate::model::item::{Certainty, Item, Owner, Place};
use crate::model::layout::{FieldShape, Layout};
use crate::model::limits::LimitsDraft;
use crate::model::outcome::PlacementFault;
use crate::model::settings::Settings;
use crate::model::words::{Source, Span};
use crate::placement::board::{Board, WordKey};
use crate::placement::forms::apply_forms;
use crate::placement::sources::{SourceText, WordState};

/// What a placement is checked against.
#[derive(Clone, Copy, Debug)]
pub struct PlaceContext<'a> {
    /// The layout.
    pub layout: &'a Layout,
    /// The limits.
    pub limits: &'a LimitsDraft,
    /// The sources that existed when the placement was asked for.
    pub known: &'a BTreeSet<Source>,
    /// The settings, for the languages the rules of form read.
    pub settings: &'a Settings,
}

/// A placement that passed: the engine's new items, and how many words it left uncovered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated {
    /// The engine's items after the placement.
    pub items: Vec<Item>,
    /// Live words of known sources that no item and no question holds.
    pub uncovered: u32,
}

/// Words already accounted for while checking.
struct Seen {
    persons: BTreeSet<WordKey>,
    asked: BTreeSet<WordKey>,
    placed: BTreeMap<WordKey, usize>,
    item: usize,
    kept: BTreeSet<ItemId>,
    next_id: ItemId,
}

/// Checks a proposal against the board. Nothing changes; the caller applies the result.
pub fn validate(
    board: &Board,
    proposal: &Proposal,
    context: PlaceContext<'_>,
) -> Result<Validated, PlacementFault> {
    let item_count = u64::try_from(proposal.items.len()).unwrap_or(u64::MAX);
    if item_count > context.limits.items_max {
        return Err(PlacementFault::TooMany);
    }
    let (persons, asked) = board.reserved_words();
    let next_id = board.items.next_id();
    let mut seen = Seen {
        persons,
        asked,
        placed: BTreeMap::new(),
        item: 0,
        kept: BTreeSet::new(),
        next_id,
    };
    let mut items = Vec::with_capacity(proposal.items.len());
    for (index, proposed) in proposal.items.iter().enumerate() {
        seen.item = index;
        check_place(&proposed.place, context.layout)?;
        check_spans(board, proposed, context.limits, &mut seen)?;
        let id = item_id(board, proposed.keep, &mut seen)?;
        items.push(build_item(board, proposed, id)?);
    }
    check_decisive_kept_whole(board, &seen, (proposal, context.layout))?;
    apply_forms(board, proposal, (&mut items, context.settings))?;
    let uncovered = count_uncovered(board, &seen, context.known);
    Ok(Validated { items, uncovered })
}

/// A field must exist, take words, and have a row exactly when it repeats.
fn check_place(place: &Place, layout: &Layout) -> Result<(), PlacementFault> {
    let Place::Field { field, row } = place else {
        return Ok(());
    };
    match layout.shape(field) {
        None | Some(FieldShape::Group) => Err(PlacementFault::UnknownField),
        Some(FieldShape::Plain) if *row != 0 => Err(PlacementFault::BadRow),
        Some(FieldShape::InRows) if *row == 0 => Err(PlacementFault::BadRow),
        Some(FieldShape::Plain | FieldShape::InRows) => Ok(()),
    }
}

/// Every span must hold live words of a known source that no one else holds.
fn check_spans(
    board: &Board,
    proposed: &ProposedItem,
    limits: &LimitsDraft,
    seen: &mut Seen,
) -> Result<(), PlacementFault> {
    let span_count = u64::try_from(proposed.spans.len()).unwrap_or(u64::MAX);
    if span_count > limits.item_spans_max {
        return Err(PlacementFault::TooMany);
    }
    if proposed.spans.is_empty() {
        return Err(PlacementFault::EmptySpan);
    }
    proposed
        .spans
        .iter()
        .try_for_each(|span| check_span(board, span, seen))
}

/// Checks one span and records its words as placed.
fn check_span(board: &Board, span: &Span, seen: &mut Seen) -> Result<(), PlacementFault> {
    if span.words.is_empty() {
        return Err(PlacementFault::EmptySpan);
    }
    let text = board
        .sources
        .get(span.source)
        .ok_or(PlacementFault::SourceGone)?;
    if span.words.end > text.len() {
        return Err(PlacementFault::SpanOutOfRange);
    }
    if text.persons {
        return Err(PlacementFault::PersonsWords);
    }
    (span.words.start..span.words.end)
        .try_for_each(|word| claim_word(text, (span.source, word), seen))
}

/// Records one word as placed, unless it is gone or someone else holds it.
fn claim_word(text: &SourceText, key: WordKey, seen: &mut Seen) -> Result<(), PlacementFault> {
    if text.state(key.1) != Some(WordState::Live) {
        return Err(PlacementFault::SourceGone);
    }
    if seen.persons.contains(&key) {
        return Err(PlacementFault::PersonsWords);
    }
    if seen.placed.insert(key, seen.item).is_some() {
        return Err(PlacementFault::WordTwice);
    }
    Ok(())
}

/// A decisive word stays in one item with the word after it, so that no field can read "water"
/// for "no water" or "mm" for "12 mm". The next word may also be the person's or wait in a
/// question; it may not be left out or put in another item. A field the layout declares to take
/// a decisive word by itself (a side, a number with its unit on the form, a yes or no) may.
fn check_decisive_kept_whole(
    board: &Board,
    seen: &Seen,
    (proposal, layout): (&Proposal, &Layout),
) -> Result<(), PlacementFault> {
    let stands_alone = |item: usize| {
        let place = proposal.items.get(item).map(|proposed| &proposed.place);
        matches!(place, Some(Place::Field { field, .. }) if layout.holds_alone(field))
    };
    for ((source, word), item) in &seen.placed {
        let Some(text) = board.sources.get(*source) else {
            continue;
        };
        if stands_alone(*item) {
            continue;
        }
        let next = word.saturating_add(1);
        if !text.binds_next(*word) || text.state(next) != Some(WordState::Live) {
            continue;
        }
        let key = (*source, next);
        let held_elsewhere = seen.persons.contains(&key) || seen.asked.contains(&key);
        match seen.placed.get(&key) {
            Some(other) if other == item => {}
            None if held_elsewhere => {}
            Some(_) | None => return Err(PlacementFault::SplitsDecisive),
        }
    }
    Ok(())
}

/// The id of the item: a kept one of the engine's, or the next new one.
fn item_id(board: &Board, keep: Option<ItemId>, seen: &mut Seen) -> Result<ItemId, PlacementFault> {
    let Some(id) = keep else {
        let id = seen.next_id;
        seen.next_id = ItemId(id.0.saturating_add(1));
        return Ok(id);
    };
    let item = board.items.get(id).ok_or(PlacementFault::UnknownItem)?;
    if item.owner == Owner::Person {
        return Err(PlacementFault::PersonsItem);
    }
    if !seen.kept.insert(id) {
        return Err(PlacementFault::KeptTwice);
    }
    Ok(id)
}

/// Builds the item: its text from its spans, its certainty lowered for words in doubt.
fn build_item(board: &Board, proposed: &ProposedItem, id: ItemId) -> Result<Item, PlacementFault> {
    let text = board
        .sources
        .text_of(&proposed.spans)
        .ok_or(PlacementFault::SpanOutOfRange)?;
    let doubtful = proposed.spans.iter().any(|span| {
        board
            .sources
            .get(span.source)
            .is_some_and(|source| source.doubtful)
    });
    let disputes = board.disputes_of(&proposed.spans);
    let certainty = if doubtful || !disputes.is_empty() {
        Certainty::ToConfirm
    } else {
        proposed.certainty
    };
    Ok(Item {
        id,
        owner: Owner::Engine,
        place: proposed.place.clone(),
        certainty,
        spans: proposed.spans.clone(),
        text: Spoken::new(text),
        disputes,
        forms: Vec::new(),
    })
}

/// Live words of known sources that the placement, the person and the questions leave out.
fn count_uncovered(board: &Board, seen: &Seen, known: &BTreeSet<Source>) -> u32 {
    let mut count: u32 = 0;
    for source in known {
        let Some(text) = board.sources.get(*source) else {
            continue;
        };
        if text.persons {
            continue;
        }
        let held = |word: u32| {
            let key = (*source, word);
            seen.placed.contains_key(&key)
                || seen.persons.contains(&key)
                || seen.asked.contains(&key)
        };
        let live = (0..text.len()).filter(|word| text.state(*word) == Some(WordState::Live));
        count = count.saturating_add(
            u32::try_from(live.filter(|word| !held(*word)).count()).unwrap_or(u32::MAX),
        );
    }
    count
}
