//! News of committed events, for a host that waits for them: every time a dictation journals new
//! events (or the host's view of them changes), the hub tells every waker the host registered
//! ([`Hub::on_news`]), at once, from the call that journalled them. A waiting pull wakes then,
//! for any dictation, also one opened after it began waiting.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::hub::Hub;

/// A waker: called with no lock of the host's held; it must return at once.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The news of a hub: a count of changes and the wakers to tell.
#[derive(Default)]
pub(crate) struct News {
    changes: AtomicU64,
    wakers: Mutex<Vec<Waker>>,
}

impl News {
    /// New events were journalled, or the host's view changed: every waker is told.
    pub(crate) fn tell(&self) {
        let _before = self.changes.fetch_add(1, Ordering::SeqCst);
        let wakers = self
            .wakers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for wake in wakers {
            wake();
        }
    }
}

impl Hub {
    /// Registers a waker told whenever any dictation journals new events: a host's long poll of
    /// the committed events waits on it rather than looking again and again. It is called from
    /// the call that journalled them, so it must return at once (a `tokio::sync::Notify`'s
    /// `notify_waiters`, say).
    pub fn on_news(&self, wake: Waker) {
        let mut wakers = self
            .shared
            .news
            .wakers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        wakers.push(wake);
    }

    /// How many times the hub has told its news so far: a host that read the commits after this
    /// number has seen every change before it.
    #[must_use]
    pub fn news_count(&self) -> u64 {
        self.shared.news.changes.load(Ordering::SeqCst)
    }
}
