//! What every transport shares: the hub, how callers are named, the limits of the transports,
//! the signal that the server shuts down, and the bell that wakes the ticker after a command.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use shruti_core::Answer;
use shruti_server::{Caller, ClientCommand, ClientMessage, Hub, SendError};
use tokio::sync::{Notify, watch};

use crate::access::{Credentials, Identify};
use crate::link::Link;
use crate::metrics::Metrics;
use crate::pump::PumpSettings;
use crate::sessions::HttpSessions;

/// The peer's address of a request; the listener gives it to every request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer(pub SocketAddr);

/// The limits of the transports. Every wait has a time limit and every buffer a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransportLimits {
    /// How long a client has for its hello after it connected.
    pub hello_timeout: Duration,
    /// How long one message may wait for a client to take it; then the client is dropped.
    pub send_timeout: Duration,
    /// The largest message a client may send, in bytes (a sound frame in base64 included).
    pub message_bytes_max: usize,
    /// Messages between the hub's queue and one client's connection.
    pub channel_messages_max: usize,
    /// HTTP sessions (server-sent events with commands) at once.
    pub http_sessions_max: usize,
    /// How long an HTTP session with no stream and no request is kept.
    pub http_idle: Duration,
}

/// Default limits: a hello in 10 s, 10 s for a client to take a message, 1 MiB per message
/// (more than 30 s of 16 kHz sound in base64), 64 messages in flight, 1000 HTTP sessions kept
/// 60 s when idle.
impl Default for TransportLimits {
    fn default() -> TransportLimits {
        TransportLimits {
            hello_timeout: Duration::from_secs(10),
            send_timeout: Duration::from_secs(10),
            message_bytes_max: 1 << 20,
            channel_messages_max: 64,
            http_sessions_max: 1000,
            http_idle: Duration::from_secs(60),
        }
    }
}

/// Requests in a control channel: a reader asks for little and waits for the pump.
pub(crate) const CONTROL_MESSAGES_MAX: usize = 8;

/// What the transports share.
pub struct Served {
    /// The hub.
    pub hub: Hub,
    /// Names callers.
    pub identify: Arc<dyn Identify>,
    /// The transports' limits.
    pub limits: TransportLimits,
    /// Becomes true when the server shuts down.
    pub shutdown: watch::Receiver<bool>,
    /// Rung after every command, so the ticker looks at the deadlines again.
    pub ticker: Arc<Notify>,
    /// The monitoring numbers.
    pub metrics: Arc<Metrics>,
    /// The console page and readiness.
    pub options: ServeOptions,
    /// The sessions of the HTTP transport.
    pub(crate) sessions: HttpSessions,
    /// What is known of parts (`label`, `saidAtMs`, `rehomedFrom`, `soundSha256`), added to
    /// their phrases.
    pub marks: Arc<crate::marks::Marks>,
    /// Parts clients lost on their devices (`lostOnDevice`), for the committer's pull.
    pub device_lost: crate::device_lost::Reports,
    /// Rung by `POST /v1/admin/drain`: the server's run drains and stops ([`crate::drain`]).
    pub drain: crate::drain::Bell,
    /// Sankshep, set once when the config enables it; empty (the default) the hub takes no
    /// Sankshep part and its welcomes do not offer it.
    pub sankshep: std::sync::OnceLock<Arc<crate::sankshep::Sankshep>>,
}

impl Served {
    /// The shared state of a server, with marks of its own.
    #[must_use]
    pub fn new(parts: ServedParts) -> Arc<Served> {
        Served::with_marks(parts, Arc::default())
    }

    /// The shared state of a server whose phrases carry these marks: the same the worlds keep
    /// each heard part's digest in ([`crate::worlds::ConfigWorlds::with_marks`]), made before
    /// the hub.
    #[must_use]
    pub fn with_marks(parts: ServedParts, marks: Arc<crate::marks::Marks>) -> Arc<Served> {
        let sessions = HttpSessions::new(parts.limits.http_sessions_max, parts.limits.http_idle);
        Arc::new(Served {
            hub: parts.hub,
            identify: parts.identify,
            limits: parts.limits,
            shutdown: parts.shutdown,
            ticker: parts.ticker,
            metrics: parts.metrics,
            marks,
            device_lost: crate::device_lost::Reports::default(),
            drain: crate::drain::Bell::default(),
            sankshep: std::sync::OnceLock::new(),
            options: parts.options,
            sessions,
        })
    }

    /// The caller named by a request's headers and peer.
    #[must_use]
    pub fn caller(&self, headers: &HeaderMap, peer: Option<Peer>) -> Option<Caller> {
        let bearer = bearer(headers);
        let credentials = Credentials {
            bearer: bearer.as_deref(),
            peer: peer.map(|Peer(address)| address),
        };
        self.identify.identify(&credentials)
    }

    /// Sends a client's command: notes a cut for the time to its phrase, waits for the core's
    /// answer, and rings the ticker. A cut that is not taken (not allowed, refused, a session
    /// that ended, a cut sent again) is forgotten again, so only taken cuts are timed and none
    /// is remembered for a phrase that will not come.
    ///
    /// # Errors
    ///
    /// As [`Link::send`].
    pub async fn send(&self, link: &Link, message: ClientMessage) -> Result<Answer, SendError> {
        let cut = if let (ClientCommand::Cut { part, .. }, Some(session)) =
            (&message.command, link.session())
        {
            Some((session.dictation().clone(), part.0))
        } else {
            None
        };
        if let Some((dictation, part)) = &cut {
            self.metrics.cut_sent(dictation, *part);
        }
        let sound = if let (ClientCommand::Sound(frame), Some(session)) =
            (&message.command, link.session())
        {
            let dictation = session.dictation().as_str();
            self.metrics
                .nadi()
                .sound(dictation, frame.part.0, frame.offset.0);
            Some(std::time::Instant::now())
        } else {
            None
        };
        let sent = link.send(message).await;
        if let Some(began) = sound {
            self.metrics.nadi().frame_handled(began.elapsed());
        }
        if let (Some((dictation, part)), false) = (&cut, matches!(sent, Ok(Answer::Taken))) {
            self.metrics.cut_withdrawn(dictation, *part);
        }
        self.ticker.notify_one();
        sent
    }

    /// How a pump works: within the send limit, with or without answers.
    pub(crate) const fn pump_settings(&self, answers: bool) -> PumpSettings {
        PumpSettings {
            send_timeout: self.limits.send_timeout,
            answers,
        }
    }
}

/// The caller of a request, named from its headers and its peer; `None` when unknown.
#[derive(Clone, Debug)]
pub struct Who(pub Option<Caller>);

impl FromRequestParts<Arc<Served>> for Who {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        served: &Arc<Served>,
    ) -> Result<Who, Infallible> {
        let peer = parts.extensions.get::<Peer>().copied();
        Ok(Who(served.caller(&parts.headers, peer)))
    }
}

/// What a server is made of.
pub struct ServedParts {
    /// The hub.
    pub hub: Hub,
    /// Names callers.
    pub identify: Arc<dyn Identify>,
    /// The transports' limits.
    pub limits: TransportLimits,
    /// Becomes true when the server shuts down.
    pub shutdown: watch::Receiver<bool>,
    /// Rung after every command.
    pub ticker: Arc<Notify>,
    /// The monitoring numbers; give the same to the hub as its `observe`.
    pub metrics: Arc<Metrics>,
    /// The console page and readiness.
    pub options: ServeOptions,
}

/// What a server offers beyond the transports, and what it checks of a browser's requests.
#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// Serve the console page at `/`.
    pub console: bool,
    /// Whether the server is ready (recognisers loaded): `GET /readyz`.
    pub ready: Arc<AtomicBool>,
    /// The server lets callers on this computer in by their address (`allow-local`): every
    /// request must name a loopback host (`localhost`, `127.0.0.1`, `[::1]`), so a web page
    /// elsewhere cannot reach it through a name that points here, and a WebSocket must come
    /// from a page of this server.
    pub local_only: bool,
    /// Web origins (`https://app.example`) besides the server's own whose pages may open a
    /// WebSocket. When empty and not `local_only`, the origin is not checked (callers then need
    /// a token, which a page elsewhere does not have).
    pub allowed_origins: Vec<String>,
    /// How often a WebSocket is pinged; a socket that has sent nothing (not even the answer to
    /// the last ping) by the next ping is closed.
    pub websocket_ping: Duration,
}

/// The default time between WebSocket pings: 30 s.
pub const WEBSOCKET_PING_DEFAULT: Duration = Duration::from_secs(30);

/// No console; ready at once; no origin list; a ping every 30 s.
impl Default for ServeOptions {
    fn default() -> ServeOptions {
        ServeOptions {
            console: false,
            ready: Arc::new(AtomicBool::new(true)),
            local_only: false,
            allowed_origins: Vec::new(),
            websocket_ping: WEBSOCKET_PING_DEFAULT,
        }
    }
}

/// The token of an `Authorization: Bearer` header (the scheme in any case), or of a WebSocket
/// protocol `bearer.<token>` (a browser cannot set headers on a WebSocket).
#[must_use]
pub fn bearer(headers: &HeaderMap) -> Option<String> {
    let header = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            let (scheme, token) = value.trim().split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then_some(token)
        });
    if let Some(token) = header {
        return Some(token.trim().to_owned());
    }
    headers
        .get_all(axum::http::header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .find_map(|protocol| protocol.trim().strip_prefix("bearer."))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_server::contract::fixture::{Fixture, PROFILE, cut, hub_settings};
    use shruti_server::{Hello, Role};

    // covers: REQ-SERVE-028
    #[test]
    fn the_bearer_scheme_is_read_in_any_case() {
        for value in ["Bearer abc", "bearer abc", "BEARER  abc ", "bEaReR abc"] {
            let mut headers = HeaderMap::new();
            let _none = headers.insert(AUTHORIZATION, value.parse().unwrap());
            assert_eq!(bearer(&headers).as_deref(), Some("abc"), "{value}");
        }
        let mut basic = HeaderMap::new();
        let _none = basic.insert(AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(bearer(&basic), None);
    }

    // covers: REQ-SERVE-029
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cut_that_is_not_taken_is_not_timed() {
        let fixture = Fixture::new(hub_settings()).unwrap();
        fixture.access.allow("viewer", Role::Viewer);
        fixture.access.allow("speaker", Role::Speaker);
        let (_stop, shutdown) = watch::channel(false);
        let metrics = Arc::new(Metrics::new());
        let served = Served::new(ServedParts {
            hub: fixture.hub.clone(),
            identify: Arc::new(crate::access::Access::deny_all()),
            limits: TransportLimits::default(),
            shutdown,
            ticker: Arc::new(Notify::new()),
            metrics: Arc::clone(&metrics),
            options: ServeOptions::default(),
        });
        let open = Hello::Open {
            profile: PROFILE.to_owned(),
            role: Role::Speaker,
        };
        let speaker = Link::connect(&served.hub, Caller::new("speaker"), open)
            .await
            .unwrap();
        let attach = Hello::Attach {
            dictation: speaker.session().unwrap().dictation().clone(),
            role: Role::Viewer,
            received: shruti_core::Seq(0),
        };
        let viewer = Link::connect(&served.hub, Caller::new("viewer"), attach)
            .await
            .unwrap();
        let message = ClientMessage {
            ask: 1,
            command: cut(0),
        };
        assert!(served.send(&viewer, message).await.is_err(), "not allowed");
        assert_eq!(metrics.cuts_remembered(), 0);
    }
}
