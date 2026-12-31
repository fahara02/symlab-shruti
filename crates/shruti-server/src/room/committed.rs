//! What a room keeps for the host: its committed events after the host's ack, the ack itself,
//! and how long an ended room waits for it; and the dictation's details with the host's notes.
//! The ack and the details are kept beside the journal (`Journal::keep_beside`), so a new hub
//! after a restart goes on after the last ack and still knows the details.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use shruti_core::{Event, EventKind, Seq, TimeMs};

use super::handover::journal as journal_of;
use super::{Context, Room};
use crate::commits::NOTES_MAX;
use crate::journal::Beside;
use crate::journal::details::{self, Details};
use crate::message::CloseReason;
use crate::role::Role;

/// What the host reads of a room without its lock: its events after the host's ack, kept as
/// they are journalled. A pull then never waits for a room busy hearing one of its parts.
#[derive(Debug, Default)]
pub(crate) struct HostView {
    /// The events after the ack, in order.
    events: VecDeque<Event>,
    /// The host's ack.
    acked: Seq,
    /// The last event shown.
    last: Seq,
}

/// A host view, shared by the room and the registry.
pub(crate) type SharedView = Arc<Mutex<HostView>>;

impl HostView {
    /// The events after `after` and after the ack, at most `max`.
    pub(crate) fn after(&self, after: Seq, max: usize) -> Vec<Event> {
        let from = after.max(self.acked);
        self.events
            .iter()
            .filter(|event| event.seq > from)
            .take(max)
            .cloned()
            .collect()
    }

    /// Takes an ack: the events up to it go.
    fn acked(&mut self, acked: Seq) {
        self.acked = self.acked.max(acked);
        while self
            .events
            .front()
            .is_some_and(|event| event.seq <= self.acked)
        {
            let _stored = self.events.pop_front();
        }
    }
}

/// A host view, locked.
fn lock_view(view: &Mutex<HostView>) -> std::sync::MutexGuard<'_, HostView> {
    view.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    /// Its host view, to share with the registry.
    pub(crate) fn view(&self) -> SharedView {
        Arc::clone(&self.view)
    }

    /// Shows the host the events journalled since it last looked, and tells the news when there
    /// are some. Called once they are journalled, before any session sees them.
    pub(crate) fn show_host(&self, context: &Context<'_>) {
        let mut view = lock_view(&self.view);
        let new = self.driver.dictation().events_after(view.last);
        let Some(last) = new.last().map(|event| event.seq) else {
            return;
        };
        let acked = view.acked;
        view.events
            .extend(new.iter().filter(|event| event.seq > acked).cloned());
        view.last = last;
        drop(view);
        context.news.tell();
    }

    /// The number of its last event.
    pub(crate) fn latest(&self) -> Seq {
        let events = self.driver.dictation().events();
        events.last().map_or(Seq(0), |event| event.seq)
    }

    /// The host stored its events up to `seq`. An ack that moves on is kept beside the journal;
    /// one that could not be kept is still held here, and after a restart the host is given its
    /// events again (at least once, never lost).
    pub(crate) fn ack(&mut self, seq: Seq, context: &Context<'_>) {
        if seq > self.acked {
            self.acked = seq.min(self.latest());
            lock_view(&self.view).acked(self.acked);
            let bytes = details::encode_acked(self.acked);
            let _kept_or_given_again =
                journal_of(context).keep_beside(&self.id, Beside::Acked, Some(&bytes));
        }
    }

    /// After a rebuild: the host's ack kept beside the journal, at most the last event.
    pub(crate) fn ack_again(&mut self, acked: Seq) {
        self.acked = acked.min(self.latest());
        lock_view(&self.view).acked(self.acked);
    }

    /// Its details.
    pub(crate) fn details(&self) -> &Details {
        &self.details
    }

    /// Takes the details it opened with or was rebuilt with; they are kept already.
    pub(crate) fn set_details(&mut self, details: Details) {
        self.details = details;
    }

    /// Sets a host's note (`None` removes it) and keeps the details beside the journal; false
    /// and nothing changed when they could not be kept or the notes are full.
    pub(crate) fn note(&mut self, key: &str, value: Option<&str>, context: &Context<'_>) -> bool {
        let mut notes: BTreeMap<String, String> = self.details.notes.clone();
        match value {
            Some(value) => {
                let new = !notes.contains_key(key);
                if new && notes.len() >= NOTES_MAX {
                    return false;
                }
                let _before = notes.insert(key.to_owned(), value.to_owned());
            }
            None => {
                if notes.remove(key).is_none() {
                    return true;
                }
            }
        }
        if self.details.notes == notes {
            return true;
        }
        let details = Details {
            notes,
            ..self.details.clone()
        };
        let kept = journal_of(context)
            .keep_beside(&self.id, Beside::Details, Some(&details.encode()))
            .is_ok();
        if kept {
            self.details = details;
        }
        kept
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
