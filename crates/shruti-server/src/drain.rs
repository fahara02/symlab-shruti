//! Draining before a stop (a restart, a deploy): the hub takes no new dictation and no new
//! session (each refused as [`Refusal::Draining`]), and every session ends with
//! [`crate::ServerMessage::GoAway`] as its last message, so its client attaches again after a
//! moment, to the same address. The dictations go on: a hearing under way ends and its phrase is
//! journalled; then the host stops the process, and the next start rebuilds every dictation from
//! its journal.

use crate::hub::{Hub, lock, try_lock};
use crate::message::Refusal;
use crate::room;

impl Hub {
    /// Begins draining: from now on a new dictation or session is refused as
    /// [`Refusal::Draining`], and every session ends with `goAway { retry_after_ms }`. A
    /// dictation busy hearing ends its sessions once its hearing is done, so this call may wait
    /// for the slowest hearing under way; call it off the async workers. Draining again changes
    /// nothing but the time clients are told to wait.
    pub fn drain(&self, retry_after_ms: u64) {
        *lock(&self.shared.draining) = Some(retry_after_ms);
        let mut busy = Vec::new();
        let now = self.shared.clock.now();
        for (_id, room) in self.rooms() {
            let told = try_lock(&room)
                .map(|mut free| free.go_away(retry_after_ms, now))
                .is_some();
            if !told {
                busy.push(room);
            }
        }
        for room in busy {
            room::lock(&room).go_away(retry_after_ms, self.shared.clock.now());
        }
    }

    /// Whether the hub drains ([`Hub::drain`]).
    #[must_use]
    pub fn draining(&self) -> bool {
        lock(&self.shared.draining).is_some()
    }

    /// Dictations busy now: a call holds them (a recogniser hears one of their parts). Once it
    /// is 0 after [`Hub::drain`], nothing is under way and every phrase heard is journalled.
    #[must_use]
    pub fn busy(&self) -> usize {
        self.rooms()
            .iter()
            .filter(|(_id, room)| try_lock(room).is_none())
            .count()
    }

    /// Runs `then` while the journal is held: no record is being written meanwhile, and every
    /// record written before is as durable as the journal promises. A host that must stop at
    /// once (a second stop signal) exits inside `then`, so no record is cut short.
    pub fn with_journal_held<T>(&self, then: impl FnOnce() -> T) -> T {
        let _held = lock(&self.shared.journal);
        then()
    }

    /// The refusal of a new dictation or session while the hub drains.
    pub(crate) fn refuse_while_draining(&self) -> Result<(), Refusal> {
        match *lock(&self.shared.draining) {
            Some(retry_after_ms) => Err(Refusal::Draining { retry_after_ms }),
            None => Ok(()),
        }
    }
}
