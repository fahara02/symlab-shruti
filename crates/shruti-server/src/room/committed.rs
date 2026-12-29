//! What a room keeps for the host: its committed events after the host's ack, the ack itself,
//! and how long an ended room waits for it.

use shruti_core::{Event, EventKind, Seq, TimeMs};

use super::Room;
use crate::message::CloseReason;
use crate::role::Role;

impl Room {
    /// The number of its last event.
    pub(crate) fn latest(&self) -> Seq {
        let events = self.driver.dictation().events();
        events.last().map_or(Seq(0), |event| event.seq)
    }

    /// Its events after `after`, at most `max`.
    pub(crate) fn events_after(&self, after: Seq, max: usize) -> Vec<Event> {
        let after = after.max(self.acked);
        let events = self.driver.dictation().events_after(after);
        events.iter().take(max).cloned().collect()
    }

    /// The host stored its events up to `seq`.
    pub(crate) fn ack(&mut self, seq: Seq) {
        if seq > self.acked {
            self.acked = seq.min(self.latest());
        }
    }

    /// Sessions, whether one speaks, its last event and the host's ack.
    pub(crate) fn counts(&self) -> (u64, bool, Seq, Seq) {
        let sessions = u64::try_from(self.members.len()).unwrap_or(u64::MAX);
        let speaker = self
            .members
            .values()
            .any(|member| member.role == Role::Speaker);
        (sessions, speaker, self.latest(), self.acked)
    }

    /// Whether it may go now: never acked in full and its hold not over, it waits.
    pub(crate) fn may_go(&mut self, now: TimeMs, hold_ms: u64) -> bool {
        if hold_ms == 0 || self.acked >= self.latest() {
            return true;
        }
        let since = *self.done_at.get_or_insert(now);
        TimeMs(since.0.saturating_add(hold_ms)).has_come(now)
    }

    /// What goes unacked: the first and last seq, and the phrases and words among them.
    pub(crate) fn unacked(&self) -> Option<(Seq, Seq, u64, u64)> {
        let events = self.driver.dictation().events_after(self.acked);
        let first = events.first()?.seq;
        let last = events.last()?.seq;
        let (mut phrases, mut words) = (0_u64, 0_u64);
        for event in events {
            if let EventKind::Phrase(phrase) = &event.kind {
                phrases = phrases.saturating_add(1);
                let count = phrase.text.as_str().split_whitespace().count();
                words = words.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
            }
        }
        Some((first, last, phrases, words))
    }

    /// Ends the dictation with the host's reason: every session is closed as withdrawn.
    pub(crate) fn end_for(&mut self, detail: Option<&str>) {
        let members: Vec<u64> = self.members.keys().copied().collect();
        for member in members {
            self.close_member_for(member, CloseReason::Revoked, detail.map(str::to_owned));
        }
        self.ended = Some(CloseReason::Revoked);
    }
}
