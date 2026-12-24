//! The sessions of the HTTP transport. Server-sent events carry the hub's messages one way and
//! `POST` requests the client's the other, so a session lives between requests under an id
//! nobody can guess, bound to the caller that opened it (the person it acts for included). The
//! table is bounded. A session is dropped, which detaches its client, once it had no activity
//! for the idle time: no request, no poll and no message written to its stream. A held stream
//! of server-sent events keeps it; a polling client keeps it only by polling.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use shruti_server::Caller;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::link::Link;
use crate::pump::{Control, Outgoing};

/// Random bytes in a session id: 128 bits.
const SESSION_ID_BYTES: usize = 16;

/// The stream that carries a session's messages now.
pub(crate) struct Streaming {
    /// Requests to its pump.
    pub(crate) control: mpsc::Sender<Control>,
    /// Its pump.
    pub(crate) pumping: JoinHandle<()>,
    /// What the pump writes, when clients poll for it rather than holding a stream.
    pub(crate) poll: Option<Arc<tokio::sync::Mutex<mpsc::Receiver<Outgoing>>>>,
}

impl Streaming {
    /// Stops the pump and waits for it: with `Leave` the client gets the closing message, with
    /// `Stop` nothing more.
    pub(crate) async fn stop(self, how: Control) {
        let _pump_gone = self.control.send(how).await;
        let _pumped = self.pumping.await;
    }
}

/// One HTTP session.
pub(crate) struct HttpSession {
    /// The caller that opened it, with the person it acts for; every request must come from the
    /// same principal, and a resume attaches again as this caller.
    pub(crate) caller: Caller,
    /// The hub session; a resume replaces it, and it is `None` only while it does.
    pub(crate) link: tokio::sync::Mutex<Option<Link>>,
    /// Its stream, while one is open. Whoever replaces the stream holds this lock until the new
    /// one is in place, so a session has one stream at a time.
    pub(crate) stream: tokio::sync::Mutex<Option<Streaming>>,
    /// The last activity: a request, a poll, or a message written to its stream.
    last_used: Mutex<Instant>,
    /// The number of the last event handed to the client by polling.
    pub(crate) delivered: AtomicU64,
}

impl HttpSession {
    /// Whether a stream of server-sent events is held open now. A polling stream does not count:
    /// its client keeps the session only by polling.
    fn streaming(&self) -> bool {
        self.stream.try_lock().map_or(true, |stream| {
            stream
                .as_ref()
                .is_some_and(|open| open.poll.is_none() && !open.pumping.is_finished())
        })
    }

    /// Notes activity now.
    pub(crate) fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    /// Stops the stream, if one is open, and waits for its pump: with `Leave` the client gets the
    /// closing message, with `Stop` nothing more.
    pub(crate) async fn stop_stream(&self, how: Control) {
        let open = self.stream.lock().await.take();
        if let Some(open) = open {
            open.stop(how).await;
        }
    }
}

/// Why a session was not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeepError {
    /// The table is full.
    Full,
    /// No id could be made.
    NoId,
}

/// The table of sessions.
pub(crate) struct HttpSessions {
    table: Mutex<HashMap<String, Arc<HttpSession>>>,
    sessions_max: usize,
    idle: Duration,
}

impl HttpSessions {
    /// An empty table.
    pub(crate) fn new(sessions_max: usize, idle: Duration) -> HttpSessions {
        HttpSessions {
            table: Mutex::new(HashMap::new()),
            sessions_max,
            idle,
        }
    }

    /// Keeps a new session for the caller; its id.
    pub(crate) fn keep(&self, caller: &Caller, link: Link) -> Result<String, KeepError> {
        self.sweep();
        let id = new_id().ok_or(KeepError::NoId)?;
        let mut table = lock(&self.table);
        if table.len() >= self.sessions_max || table.contains_key(&id) {
            return Err(KeepError::Full);
        }
        let session = HttpSession {
            caller: caller.clone(),
            link: tokio::sync::Mutex::new(Some(link)),
            stream: tokio::sync::Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            delivered: AtomicU64::new(0),
        };
        let _none = table.insert(id.clone(), Arc::new(session));
        Ok(id)
    }

    /// The session with this id, if this principal opened it; marks it used.
    pub(crate) fn find(&self, id: &str, principal: &str) -> Option<Arc<HttpSession>> {
        let table = lock(&self.table);
        let session = table
            .get(id)
            .filter(|session| session.caller.principal == principal)?;
        session.touch();
        Some(Arc::clone(session))
    }

    /// Takes a session out of the table.
    pub(crate) fn forget(&self, id: &str) -> Option<Arc<HttpSession>> {
        lock(&self.table).remove(id)
    }

    /// Drops every session with no held stream and no activity for the idle time. Dropping the
    /// last handle of a session drops its link (which detaches the client) and its stream's
    /// control and receiver, which stops its pump.
    pub(crate) fn sweep(&self) {
        let now = Instant::now();
        let idle = self.idle;
        let gone: Vec<Arc<HttpSession>> = {
            let mut table = lock(&self.table);
            let stale: Vec<String> = table
                .iter()
                .filter(|(_id, session)| {
                    let since = now.saturating_duration_since(*lock(&session.last_used));
                    since >= idle && !session.streaming()
                })
                .map(|(id, _session)| id.clone())
                .collect();
            stale.iter().filter_map(|id| table.remove(id)).collect()
        };
        for session in gone {
            if let Ok(mut stream) = session.stream.try_lock() {
                if let Some(open) = stream.take() {
                    open.pumping.abort();
                }
            }
        }
    }
}

/// A new session id: 32 hex digits from the operating system's random source.
fn new_id() -> Option<String> {
    let mut bytes = [0_u8; SESSION_ID_BYTES];
    getrandom::fill(&mut bytes).ok()?;
    let mut id = String::with_capacity(SESSION_ID_BYTES.saturating_mul(2));
    for byte in bytes {
        write!(id, "{byte:02x}").ok()?;
    }
    Some(id)
}

/// Locks the table or a moment. Every change under these locks is one call on a map or a value.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
