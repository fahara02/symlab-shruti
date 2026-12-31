//! What a room sends: a new session's first messages, and what every session gets of a call's
//! steps.

use shruti_core::{Seq, Step};

use super::Room;
use crate::message::ServerMessage;
use crate::role::Role;

impl Room {
    /// The first messages of a new session.
    pub(super) fn catch_up(
        &self,
        (role, lease): (Role, Option<String>),
        received: Seq,
        resume_events_max: u64,
    ) -> Vec<ServerMessage> {
        let dictation = self.driver.dictation();
        let latest = dictation.events().last().map_or(Seq(0), |event| event.seq);
        let next = (role == Role::Speaker).then(|| dictation.next_free());
        let mut messages = vec![ServerMessage::Welcome {
            dictation: self.id.clone(),
            role,
            latest,
            lease,
            next,
        }];
        let after = dictation.events_after(received);
        let count = u64::try_from(after.len()).unwrap_or(u64::MAX);
        if received > latest || count > resume_events_max {
            messages.push(ServerMessage::Snapshot {
                board: Box::new(dictation.board().clone()),
                focus: dictation.durable().focus.clone(),
                latest,
            });
        } else {
            messages.extend(after.iter().cloned().map(ServerMessage::Event));
        }
        messages.extend(self.speakers.messages());
        messages.push(ServerMessage::Readiness(Box::new(self.readiness.clone())));
        if let (Role::Speaker, Some(note)) = (role, self.resend) {
            messages.push(ServerMessage::Note(note));
        }
        messages
    }
}

/// What every session gets from the steps, in order: per step its events, live words, notes
/// and failures. Wishes are the hub's own work and are not sent.
pub(super) fn broadcast(steps: Vec<Step>) -> Vec<ServerMessage> {
    let mut messages = Vec::new();
    for step in steps {
        messages.extend(step.events.into_iter().map(ServerMessage::Event));
        messages.extend(step.live.into_iter().map(ServerMessage::Live));
        messages.extend(step.notes.into_iter().map(ServerMessage::Note));
        messages.extend(step.failures.into_iter().map(ServerMessage::Failure));
    }
    messages
}
