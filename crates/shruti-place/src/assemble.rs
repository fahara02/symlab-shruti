//! From routed sentences to a proposal. Neighbouring sentences going to the same place become one
//! item when the first ends with its stop; two sentences the joining rule cut where a part ended
//! without one stay two items, so they never read as one. Words in a row of one source become one
//! span. An item of the engine's that starts with
//! the same word in the same place keeps its id, so the host sees it changed, not removed and
//! added again.

use std::collections::BTreeMap;

use shruti_core::{Board, ItemId, Owner, Place, Proposal, ProposedItem, Span, WordRange};

use crate::route::Routed;
use crate::words::Word;

/// The proposal for routed sentences.
#[must_use]
pub fn assemble(routed: &[Routed<'_>], board: &Board) -> Proposal {
    let mut keepable = keepable_ids(board);
    let mut items: Vec<ProposedItem> = Vec::new();
    let mut ended = true;
    for sentence in routed {
        let spans = spans_of(sentence.words);
        let follows = ended;
        ended = sentence.words.last().is_none_or(|word| word.ends_sentence);
        match items.last_mut() {
            Some(last)
                if follows
                    && last.place == sentence.place
                    && last.certainty == sentence.certainty =>
            {
                join(&mut last.spans, spans);
            }
            Some(_) | None => items.push(ProposedItem {
                keep: None,
                place: sentence.place.clone(),
                certainty: sentence.certainty,
                spans,
            }),
        }
    }
    for item in &mut items {
        item.keep = item
            .spans
            .first()
            .and_then(|first| keepable.remove(&(item.place.clone(), *first)));
    }
    items.retain(|item| !item.spans.is_empty());
    Proposal {
        forms: Vec::new(),
        items,
    }
}

/// Spans of words in spoken order: one span for each run of one source.
#[must_use]
pub fn spans_of(words: &[Word]) -> Vec<Span> {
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

/// Appends spans, joining the last with the first when they continue each other.
fn join(into: &mut Vec<Span>, more: Vec<Span>) {
    for span in more {
        match into.last_mut() {
            Some(last) if last.source == span.source && last.words.end == span.words.start => {
                last.words.end = span.words.end;
            }
            Some(_) | None => into.push(span),
        }
    }
}

/// The engine's items by place and first span: ids a new placement may keep.
fn keepable_ids(board: &Board) -> BTreeMap<(Place, Span), ItemId> {
    let engine = board
        .items
        .iter()
        .filter(|item| item.owner == Owner::Engine);
    engine
        .filter_map(|item| Some(((item.place.clone(), *item.spans.first()?), item.id)))
        .collect()
}
