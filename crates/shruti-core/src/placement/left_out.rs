//! Words left out: live words that no item holds and no open question waits on. When placements
//! were refused twice, the core shows them itself, as "not placed" items made of spans, so they
//! stand in the board and in an event, never only in a count.

use std::collections::BTreeSet;

use crate::base::spoken::Spoken;
use crate::base::units::ItemId;
use crate::model::item::{Certainty, Item, Owner, Place};
use crate::model::words::{Span, WordRange};
use crate::placement::board::{Board, WordKey};
use crate::placement::sources::WordState;

impl Board {
    /// "Not placed" items for every run of left-out words, with ids from the next free one.
    #[must_use]
    pub fn left_out_items(&self) -> Vec<Item> {
        let held = self.held_words();
        let mut items = Vec::new();
        let mut next = self.items.next_id();
        for (source, text) in self.sources.iter().filter(|(_, text)| !text.persons) {
            let mut run: Option<u32> = None;
            for word in 0..=text.len() {
                let free =
                    text.state(word) == Some(WordState::Live) && !held.contains(&(*source, word));
                match (free, run) {
                    (true, None) => run = Some(word),
                    (false, Some(start)) => {
                        let span = Span {
                            source: *source,
                            words: WordRange { start, end: word },
                        };
                        items.push(self.not_placed_item(next, span));
                        next = ItemId(next.0.saturating_add(1));
                        run = None;
                    }
                    (true, Some(_)) | (false, None) => {}
                }
            }
        }
        items
    }

    /// Words in any item or in an open question.
    fn held_words(&self) -> BTreeSet<WordKey> {
        let mut held: BTreeSet<WordKey> = self
            .items
            .iter()
            .flat_map(|item| item.spans.iter())
            .flat_map(|span| {
                (span.words.start..span.words.end).map(move |word| (span.source, word))
            })
            .collect();
        let (_, asked) = self.reserved_words();
        held.extend(asked);
        held
    }

    /// A "not placed" item of one span, shown to confirm when its words are in doubt.
    fn not_placed_item(&self, id: ItemId, span: Span) -> Item {
        let spans = vec![span];
        let text = self.sources.text_of(&spans).unwrap_or_default();
        let disputes = self.disputes_of(&spans);
        let doubtful = self
            .sources
            .get(span.source)
            .is_some_and(crate::placement::sources::SourceText::to_confirm);
        let certainty = if doubtful || !disputes.is_empty() {
            Certainty::ToConfirm
        } else {
            Certainty::Certain
        };
        Item {
            id,
            owner: Owner::Engine,
            place: Place::NotPlaced,
            certainty,
            spans,
            text: Spoken::new(text),
            disputes,
            forms: Vec::new(),
        }
    }
}
