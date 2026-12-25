//! Marks of change: for every item and every phrase of the board, the number of the last event
//! that changed it. They are written only while events are applied, from the events' own
//! numbers, so a rebuilt dictation has the same marks. They let a host read only what changed
//! since an event it has seen (`Dictation::board_changes`), at a cost that follows the change,
//! not the length of the dictation (REQ-PERF-002).

use std::collections::{BTreeMap, BTreeSet};

use crate::base::units::{ItemId, PartNo, Seq};

/// Something on the board that changes as a whole: an item, or the reading of one phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Marked {
    /// An item: added, changed or removed.
    Item(ItemId),
    /// The reading of a phrase: its words came, or some were withdrawn or replaced.
    Part(PartNo),
}

/// The last change of every item and phrase, and the same ordered by event.
///
/// Marks say when something changed, not what the board holds: two boards with the same words,
/// items and questions are equal whatever events led to them (a rebuild adds an event, so the
/// same answer after a crash has a later number). That marks are right is checked on their
/// own: changes applied in order give the board, through rebuilds too (REQ-PERF-002).
#[derive(Clone, Debug, Default)]
pub struct Marks {
    last: BTreeMap<Marked, Seq>,
    by_seq: BTreeSet<(Seq, Marked)>,
}

impl PartialEq for Marks {
    fn eq(&self, _other: &Marks) -> bool {
        true
    }
}

impl Eq for Marks {}

impl Marks {
    /// Records that event `seq` changed `marked`.
    pub fn mark(&mut self, marked: Marked, seq: Seq) {
        if let Some(earlier) = self.last.insert(marked, seq) {
            let _was = self.by_seq.remove(&(earlier, marked));
        }
        let _new = self.by_seq.insert((seq, marked));
    }

    /// What changed after event `seq`, each once, in the order of its last change.
    pub fn after(&self, seq: Seq) -> impl Iterator<Item = Marked> + '_ {
        let from = (Seq(seq.0.saturating_add(1)), Marked::Item(ItemId(0)));
        self.by_seq.range(from..).map(|(_, marked)| *marked)
    }
}
