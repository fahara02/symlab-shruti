//! A hub session for async code: the one place where the transports meet the hub. The hub's calls
//! can wait (a cut holds its dictation while a recogniser hears it), so every call runs on the
//! runtime's blocking pool and never on an async worker. Messages for the client are taken from
//! the session's bounded queue when the session's `on_ready` callback wakes the link: nothing
//! polls. Dropping the last handle detaches the client, also on the blocking pool.

use std::sync::Arc;

use shruti_core::Answer;
use shruti_server::{
    Caller, ClientMessage, CloseReason, Hello, Hub, JoinOptions, Refusal, SendError, ServerMessage,
    Session,
};
use tokio::sync::Notify;

/// The longest a new session waits for its welcome: a speaker taking over waits while the one
/// it replaces hands over (`HANDOVER_WAIT_MS`), and the hub's ticker may see that wait end up to
/// a second late.
const WELCOME_WAIT: std::time::Duration =
    std::time::Duration::from_millis(shruti_server::HANDOVER_WAIT_MS + 2_000);

/// Why no link was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectError {
    /// The hub refused the hello; nothing changed.
    Refused(Refusal),
    /// The hub's call did not finish (its thread stopped); nothing is known to have changed.
    Broken,
}

/// A client's session, shared by the task that reads the client and the one that writes to it.
/// Clones share the session.
#[derive(Clone)]
pub struct Link {
    session: Arc<Detaching>,
    ready: Arc<Notify>,
}

/// Owns the session and detaches it off the async workers when the last handle goes.
struct Detaching(Option<Session>);

impl Link {
    /// Begins a session as the hello asks.
    ///
    /// # Errors
    ///
    /// The hub's refusal, or a call that broke.
    pub async fn connect(hub: &Hub, caller: Caller, hello: Hello) -> Result<Link, ConnectError> {
        Link::connect_with(hub, caller, hello, JoinOptions::default()).await
    }

    /// Begins a session as the hello asks, with what else it said (`takeOver`, `lease`).
    ///
    /// # Errors
    ///
    /// The hub's refusal, or a call that broke.
    pub async fn connect_with(
        hub: &Hub,
        caller: Caller,
        hello: Hello,
        options: JoinOptions,
    ) -> Result<Link, ConnectError> {
        let hub = hub.clone();
        let connected =
            tokio::task::spawn_blocking(move || hub.connect_with(&caller, &hello, &options)).await;
        let session = match connected {
            Ok(Ok(session)) => session,
            Ok(Err(refusal)) => return Err(ConnectError::Refused(refusal)),
            Err(_stopped) => return Err(ConnectError::Broken),
        };
        let ready = Arc::new(Notify::new());
        let waker = Arc::clone(&ready);
        session.on_ready(Arc::new(move || waker.notify_one()));
        // A speaker taking over from one that hands over waits for its welcome (at most the
        // hub's wait and a margin), so every transport begins with it, HTTP's response too.
        let welcomed = async {
            while session.pending() == 0 && session.closed().is_none() {
                ready.notified().await;
            }
        };
        let _waited = tokio::time::timeout(WELCOME_WAIT, welcomed).await;
        // The welcome and the catch-up were queued before the callback was set.
        ready.notify_one();
        Ok(Link {
            session: Arc::new(Detaching(Some(session))),
            ready,
        })
    }

    /// Sends one message into the dictation and waits for the core's answer, which is also in
    /// the queue. Everything the message caused is in every session's queue when it returns.
    ///
    /// # Errors
    ///
    /// As [`Session::send`]; a call that broke counts as the session closed.
    pub async fn send(&self, message: ClientMessage) -> Result<Answer, SendError> {
        let session = Arc::clone(&self.session);
        let sent = tokio::task::spawn_blocking(move || match &session.0 {
            Some(session) => session.send(message),
            None => Err(SendError::Closed(CloseReason::Left)),
        })
        .await;
        sent.unwrap_or(Err(SendError::Closed(CloseReason::Left)))
    }

    /// The next message for the client, without waiting.
    #[must_use]
    pub fn pull(&self) -> Option<ServerMessage> {
        self.session.0.as_ref().and_then(Session::pull)
    }

    /// Waits until the hub may have queued something new.
    pub async fn ready(&self) {
        self.ready.notified().await;
    }

    /// Why the session ended, once it has.
    #[must_use]
    pub fn closed(&self) -> Option<CloseReason> {
        self.session
            .0
            .as_ref()
            .map_or(Some(CloseReason::Left), Session::closed)
    }

    /// The session, for what the transports read of it (its role, its dictation).
    #[must_use]
    pub fn session(&self) -> Option<&Session> {
        self.session.0.as_ref()
    }

    /// Detaches the client now and waits until it is done, when this is the last handle; other
    /// handles keep the session until they go.
    pub async fn leave(self) {
        if let Ok(mut owned) = Arc::try_unwrap(self.session) {
            let session = owned.0.take();
            let _detached = tokio::task::spawn_blocking(move || detach(session)).await;
        }
    }
}

impl Drop for Detaching {
    fn drop(&mut self) {
        let Some(session) = self.0.take() else {
            return;
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let _detaching = runtime.spawn_blocking(move || detach(Some(session)));
            }
            Err(_outside) => detach(Some(session)),
        }
    }
}

/// Detaches a session: dropping it takes its dictation's lock, which a hearing may hold.
fn detach(session: Option<Session>) {
    let _detached_here = session;
}
