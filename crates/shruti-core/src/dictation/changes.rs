//! What changed on the board since an event the host has seen. A host that keeps the board it
//! read can bring it up to date with only the items and phrases that changed, instead of reading
//! the whole board at every step (REQ-PERF-002).
//!
//! Applying the changes to the board read at event `since` gives the board now: put each item
//! in by its id, take out the removed ids, and put each phrase's reading in the place of that
//! phrase's earlier reading. Open questions, words left out and the cursor are small and come
//! whole. The changes since event 0 are the whole board.

use crate::base::units::{ItemId, PartNo, Seq};
use crate::dictation::machine::Dictation;
use crate::model::item::Item;
use crate::placement::board::WordKey;
use crate::placement::marks::Marked;

/// The items and phrases that changed after event `since`, up to event `seq`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardChanges {
    /// The event the changes start after.
    pub since: Seq,
    /// The last event they include: the `since` of the next call.
    pub seq: Seq,
    /// Items added or changed, as they are now, by id.
    pub items: Vec<Item>,
    /// Items taken off the board, by id.
    pub removed: Vec<ItemId>,
    /// The reading of each changed phrase, in spoken order: it stands in the place of the
    /// phrase's earlier reading. Empty when no word of the phrase is live any more.
    pub reading: Vec<(PartNo, Vec<WordKey>)>,
}

/// The answer to "what changed since event `since`".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoardSince {
    /// The changes since that event.
    Changes(BoardChanges),
    /// That event is not one of this dictation's yet: read the whole board, then ask again from
    /// `seq`. Never a partial list.
    ReadWhole {
        /// The last event now.
        seq: Seq,
    },
}

impl Dictation {
    /// What changed on the board after event `since`. Costs as much as the change, not the
    /// length of the dictation. Every event of the dictation is kept, so any event from 0 to the
    /// last can be asked about; a later one answers `ReadWhole`.
    #[must_use]
    pub fn board_changes(&self, since: Seq) -> BoardSince {
        let seq = self.durable().last_seq;
        if since > seq {
            return BoardSince::ReadWhole { seq };
        }
        let board = self.board();
        let (mut items, mut removed, mut parts) = (Vec::new(), Vec::new(), Vec::new());
        for marked in board.marks.after(since) {
            match marked {
                Marked::Item(id) => match board.items.get(id) {
                    Some(item) => items.push(item.clone()),
                    None => removed.push(id),
                },
                Marked::Part(part) => parts.push(part),
            }
        }
        items.sort_unstable_by_key(|item| item.id);
        removed.sort_unstable();
        parts.sort_unstable();
        BoardSince::Changes(BoardChanges {
            since,
            seq,
            items,
            removed,
            reading: board.reading_of(&parts),
        })
    }
}
