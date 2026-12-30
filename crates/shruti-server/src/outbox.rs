//! The bounded queue of messages for one session. The dictation never waits for a client: when a
//! session's queue is full, that session is closed as too slow and the others go on. A closed
//! queue holds, after what was already in it, the one message that says why.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::message::{CloseReason, ServerMessage};

/// Called after messages were added to a session's queue, so a transport can wake the task that
/// sends them. It must return quickly and must not call back into the hub.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// A session's queue.
pub(crate) struct Outbox {
    queue: VecDeque<ServerMessage>,
    capacity: usize,
    closed: Option<CloseReason>,
    notify: Option<Notify>,
}

/// A queue shared by the dictation that fills it and the session that empties it.
pub(crate) type SharedOutbox = Arc<Mutex<Outbox>>;

/// Whether a message went in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pushed {
    /// It is queued.
    Queued,
    /// The queue was full: the session is closed as too slow now.
    Full,
    /// The session was closed before.
    Closed,
}

impl Outbox {
    /// An empty queue for at most `capacity` messages, and the closing one.
    pub(crate) fn shared(capacity: usize) -> SharedOutbox {
        Arc::new(Mutex::new(Outbox {
            queue: VecDeque::new(),
            capacity,
            closed: None,
            notify: None,
        }))
    }

    /// Adds a message; a full queue closes the session as too slow.
    pub(crate) fn push(&mut self, message: ServerMessage) -> Pushed {
        if self.closed.is_some() {
            return Pushed::Closed;
        }
        if self.queue.len() >= self.capacity {
            self.close(CloseReason::TooSlow);
            return Pushed::Full;
        }
        self.queue.push_back(message);
        Pushed::Queued
    }

    /// Closes the session: the reason is its last message. A second close changes nothing.
    pub(crate) fn close(&mut self, reason: CloseReason) {
        self.close_for(reason, None);
    }

    /// Closes with the host's own reason, when it gave one.
    pub(crate) fn close_for(&mut self, reason: CloseReason, detail: Option<String>) {
        if self.closed.is_none() {
            self.closed = Some(reason);
            self.queue.push_back(match detail {
                Some(detail) => ServerMessage::ClosedFor { reason, detail },
                None => ServerMessage::Closed(reason),
            });
        }
    }

    /// Closes the session because the hub drains: `goAway` is its last message.
    pub(crate) fn go_away(&mut self, retry_after_ms: u64) {
        if self.closed.is_none() {
            self.closed = Some(CloseReason::Draining);
            self.queue
                .push_back(ServerMessage::GoAway { retry_after_ms });
        }
    }

    /// The next message.
    pub(crate) fn pull(&mut self) -> Option<ServerMessage> {
        self.queue.pop_front()
    }

    /// Messages waiting.
    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }

    /// Why the session ended, once it has.
    pub(crate) const fn closed(&self) -> Option<CloseReason> {
        self.closed
    }

    /// The callback to call once the queue's lock is released.
    pub(crate) fn notify(&self) -> Option<Notify> {
        self.notify.clone()
    }

    /// Sets the callback.
    pub(crate) fn set_notify(&mut self, notify: Notify) {
        self.notify = Some(notify);
    }
}

/// Locks a queue. A thread that panicked while holding it cannot leave it half changed: every
/// change is one call on a `VecDeque`.
pub(crate) fn lock(outbox: &SharedOutbox) -> MutexGuard<'_, Outbox> {
    outbox.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::Failure;

    // covers: REQ-SERVER-012
    #[test]
    fn a_full_queue_closes_as_too_slow_and_says_so_last() {
        let outbox = Outbox::shared(2);
        let message = ServerMessage::Failure(Failure::WordsNotCovered { count: 1 });
        let mut queue = lock(&outbox);
        assert_eq!(queue.push(message.clone()), Pushed::Queued);
        assert_eq!(queue.push(message.clone()), Pushed::Queued);
        assert_eq!(queue.push(message.clone()), Pushed::Full);
        assert_eq!(queue.push(message.clone()), Pushed::Closed);
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.closed(), Some(CloseReason::TooSlow));
    }

    // covers: REQ-SERVER-012
    #[test]
    fn the_reason_comes_after_what_was_queued() {
        let outbox = Outbox::shared(2);
        let message = ServerMessage::Failure(Failure::WordsNotCovered { count: 1 });
        let mut queue = lock(&outbox);
        for _ in 0..4 {
            let _pushed = queue.push(message.clone());
        }
        let _first = queue.pull();
        let _second = queue.pull();
        assert_eq!(
            queue.pull(),
            Some(ServerMessage::Closed(CloseReason::TooSlow))
        );
        assert_eq!(queue.pull(), None);
    }
}
