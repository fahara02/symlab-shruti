//! A session: one client attached to one dictation with a role. This is where any transport hooks
//! in. The transport sends each client message with [`Session::send`], which returns the core's
//! answer at once, and takes what the client should get from the session's bounded queue with
//! [`Session::pull`], which never waits. [`Session::on_ready`] tells it when there is something
//! to take. The dictation never waits for the client: a queue that fills closes this session as
//! too slow, and the client attaches again from the last event it has.

use std::fmt;
use std::sync::{Arc, Mutex};

use shruti_core::Answer;

use crate::hub::{SessionSlot, Shared};
use crate::id::DictationId;
use crate::message::{ClientMessage, CloseReason, SendError, ServerMessage};
use crate::outbox::{self, Notify, SharedOutbox};
use crate::role::{Ask, Caller, Role};
use crate::room::{self, Attached, Room};

/// One client in one dictation. Dropping it detaches the client.
pub struct Session {
    shared: Arc<Shared>,
    /// Counts this session against its principal's sessions; given back when it drops.
    _slot: SessionSlot,
    room: Arc<Mutex<Room>>,
    member: u64,
    outbox: SharedOutbox,
    caller: Caller,
    role: Role,
    dictation: DictationId,
}

impl Session {
    /// A session for a client just attached.
    pub(crate) fn new(
        slot: SessionSlot,
        room: Arc<Mutex<Room>>,
        attached: Attached,
        (caller, role, dictation): (&Caller, Role, DictationId),
    ) -> Session {
        Session {
            shared: Arc::clone(&slot.shared),
            _slot: slot,
            room,
            member: attached.member,
            outbox: attached.outbox,
            caller: caller.clone(),
            role,
            dictation,
        }
    }

    /// Sends one message into the dictation and returns the core's answer, which also goes into
    /// this session's queue. The host's hook is asked first, for the role and, when the caller
    /// acts for a person, for the right to delegate: a refusal ends the session.
    ///
    /// # Errors
    ///
    /// The role may not send this (the session goes on), or the session has ended.
    pub fn send(&self, message: ClientMessage) -> Result<Answer, SendError> {
        if let Some(reason) = self.closed() {
            return Err(SendError::Closed(reason));
        }
        let ask = Ask::Send {
            dictation: &self.dictation,
            role: self.role,
        };
        let authorise = &self.shared.authorise;
        let delegates = self.caller.on_behalf_of.as_deref().is_none_or(|person| {
            authorise.allows(
                &self.caller,
                &Ask::Delegate {
                    on_behalf_of: person,
                },
            )
        });
        let allowed = delegates && authorise.allows(&self.caller, &ask);
        let mut room = room::lock(&self.room);
        if !allowed {
            let detail = authorise.reason(&self.caller, &ask);
            room.close_member_for(self.member, CloseReason::Revoked, detail);
            return Err(SendError::Closed(CloseReason::Revoked));
        }
        let context = self.shared.context(self.shared.clock.now());
        let sent = room.command(self.member, message, &context);
        drop(room);
        match (sent, self.closed()) {
            (Err(SendError::Closed(_)), Some(reason)) => Err(SendError::Closed(reason)),
            (sent, _) => sent,
        }
    }

    /// The next message for the client, without waiting; `None` when there is none now.
    #[must_use]
    pub fn pull(&self) -> Option<ServerMessage> {
        outbox::lock(&self.outbox).pull()
    }

    /// Every message waiting now.
    #[must_use]
    pub fn pull_all(&self) -> Vec<ServerMessage> {
        let mut queue = outbox::lock(&self.outbox);
        std::iter::from_fn(|| queue.pull()).collect()
    }

    /// Messages waiting.
    #[must_use]
    pub fn pending(&self) -> usize {
        outbox::lock(&self.outbox).len()
    }

    /// Why the session ended, once it has. Its last message says the same.
    #[must_use]
    pub fn closed(&self) -> Option<CloseReason> {
        outbox::lock(&self.outbox).closed()
    }

    /// Sets the callback called after messages are queued for this session, so a transport can
    /// wake the task that sends them. It runs on the thread that caused the messages.
    pub fn on_ready(&self, notify: Notify) {
        outbox::lock(&self.outbox).set_notify(notify);
    }

    /// The session's role.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// The dictation's id.
    #[must_use]
    pub const fn dictation(&self) -> &DictationId {
        &self.dictation
    }

    /// Detaches the client; the same as dropping the session.
    pub fn leave(self) {
        drop(self);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let context = self.shared.context(self.shared.clock.now());
        room::lock(&self.room).detach(self.member, &context);
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("dictation", &self.dictation)
            .field("role", &self.role)
            .field("member", &self.member)
            .finish_non_exhaustive()
    }
}
