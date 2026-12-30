//! The WebSocket transport, over HTTP/1.1 (upgrade) and HTTP/2 (extended CONNECT): one socket
//! per session. The client's first text message is its hello; then commands as JSON text, sound
//! as JSON or as a binary message, and `sync`. The hub's messages are JSON text. A message that
//! does not fit the protocol gets a `problem` and the socket closes with code 1007.
//!
//! An unknown caller is refused with 401 before the upgrade, and a page of a foreign origin with
//! 403 (see [`crate::guard`]), so neither holds a socket. The server pings every socket; one
//! that sent nothing (not even the answer to the last ping) by the next ping is closed (1001).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::http::header::WWW_AUTHENTICATE;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt as _, StreamExt as _};
use shruti_json::reader::JsonProblem;
use shruti_server::{Caller, ServerMessage};
use tokio::sync::mpsc;

use crate::connection::{Busy, ConnectionActivity};
use crate::duplex::{self, Duplex, Read};
use crate::guard;
use crate::json::{
    ClientFrame, Greeting, problem_json, read_binary_sound, read_client_frame,
    read_client_frame_marked, refusal_json, server_json, synced_json,
};
use crate::link::{ConnectError, Link};
use crate::nadi::trace::{TraceParent, of_hello};
use crate::pump::Outgoing;
use crate::sankshep::Step;
use crate::served::{Served, Who};

/// The WebSocket subprotocol of this protocol's first version.
pub const SUBPROTOCOL: &str = "shruti.v1";

/// Close code: the session ended normally.
const CLOSE_NORMAL: u16 = 1000;
/// Close code: a message did not fit the protocol.
const CLOSE_INVALID: u16 = 1007;
/// Close code: the client went quiet (no answer to a ping).
const CLOSE_GONE: u16 = 1001;
/// Close code: the hub's call broke.
const CLOSE_BROKEN: u16 = 1011;
/// Close code after `goAway`: the server restarts (RFC 6455's "service restart"); the client
/// attaches again after the time it was told.
const CLOSE_RESTART: u16 = 1012;
/// How long the socket stays open after `goAway`, so the client reads it before the close.
const GO_AWAY_LINGER: Duration = Duration::from_millis(100);

/// Takes the upgrade of `GET` (HTTP/1.1) or `CONNECT` (HTTP/2) on the WebSocket path: refuses a
/// foreign origin (403) and an unknown caller (401) before it.
pub async fn upgrade(
    State(served): State<Arc<Served>>,
    Who(caller): Who,
    (headers, uri, activity): (HeaderMap, Uri, Option<Extension<ConnectionActivity>>),
    socket: WebSocketUpgrade,
) -> Response {
    let options = &served.options;
    let allowed = &options.allowed_origins;
    if !guard::websocket_origin_passes(&headers, &uri, options.local_only, allowed) {
        return (StatusCode::FORBIDDEN, "origin not allowed\n").into_response();
    }
    let Some(caller) = caller else {
        let challenge = [(WWW_AUTHENTICATE, "Bearer")];
        return (StatusCode::UNAUTHORIZED, challenge, "no known caller\n").into_response();
    };
    let bytes_max = served.limits.message_bytes_max;
    socket
        .protocols([SUBPROTOCOL])
        .max_message_size(bytes_max)
        .max_frame_size(bytes_max)
        .on_upgrade(move |socket| async move {
            // The socket keeps its connection busy for as long as it lives.
            let _busy = activity.map(|Extension(ConnectionActivity(on))| Busy::begin(&on));
            session(served, caller, socket).await;
        })
}

/// The writing half of a socket.
type Sink = SplitSink<WebSocket, Message>;

/// One session on one socket.
async fn session(served: Arc<Served>, caller: Caller, socket: WebSocket) {
    let (mut sink, mut stream) = socket.split();
    let Some(link) = begin(&served, caller, &mut sink, &mut stream).await else {
        return;
    };
    let Duplex { pump, control, out } = Duplex::new(&served, &link);
    let heard = Arc::new(AtomicBool::new(true));
    let writing = tokio::spawn(write(Arc::clone(&served), sink, out, Arc::clone(&heard)));
    let reads = reads_of(&served, &link, stream, heard);
    duplex::run(Arc::clone(&served), link, (pump, control), reads).await;
    // The socket closes only once the client is detached, so a client that saw it close may
    // attach again at once.
    if let Ok((mut sink, code)) = writing.await {
        if code == CLOSE_RESTART {
            tokio::time::sleep(GO_AWAY_LINGER).await;
        }
        close(&served, &mut sink, code).await;
    }
}

/// The socket's messages as the session reads them: marks kept, the hub's own messages
/// answered, and a Sankshep sound decoded before the next message is read, so order holds.
fn reads_of(
    served: &Arc<Served>,
    link: &Link,
    stream: SplitStream<WebSocket>,
    heard: Arc<AtomicBool>,
) -> impl futures_util::Stream<Item = Read> + Unpin + use<> {
    let marks = Arc::clone(&served.marks);
    let dictation = link
        .session()
        .map(|session| session.dictation().as_str().to_owned());
    let (own_served, own_link) = (Arc::clone(served), link.clone());
    let reads = stream.map(move |message| {
        heard.store(true, Ordering::Relaxed);
        if let Ok(Message::Text(text)) = &message
            && let Some(sound) = crate::sankshep::read(text.as_str())
        {
            return Step::Sankshep(sound);
        }
        let (read, mark, own) = read(message);
        if let (Some(mark), Some(dictation)) = (mark, &dictation) {
            marks.keep(dictation, mark);
        }
        // A report of parts lost on the device, or of the device's stats, is the hub's own to
        // answer, after what is queued.
        Step::Ready(match own {
            Some(Own::Lost((ask, lost))) => {
                Read::Reply(crate::device_lost::take(&own_served, &own_link, ask, lost))
            }
            Some(Own::Stats((ask, stats))) => {
                Read::Reply(crate::nadi::take_stats(&own_served, &own_link, ask, stats))
            }
            None => read,
        })
    });
    let (step_served, step_link) = (Arc::clone(served), link.clone());
    Box::pin(reads.then(move |step| {
        let (served, link) = (Arc::clone(&step_served), step_link.clone());
        async move { step.resolve(&served, &link).await }
    }))
}

/// Reads the hello and attaches the caller; on a refusal or a problem, says so and closes.
async fn begin(
    served: &Served,
    caller: Caller,
    sink: &mut Sink,
    stream: &mut SplitStream<WebSocket>,
) -> Option<Link> {
    let (greeting, trace) = match first_hello(served, stream).await {
        Ok(greeting) => greeting,
        Err(problem) => return refuse(served, sink, problem, CLOSE_INVALID).await,
    };
    let caller = greeting.caller(caller);
    let resumed = crate::nadi::resumes_speaker(&greeting.hello);
    match Link::connect_with(&served.hub, caller, greeting.hello, greeting.join).await {
        Ok(link) => {
            crate::nadi::greeted(served, &link, trace, resumed);
            Some(link)
        }
        Err(ConnectError::Refused(refusal)) => {
            let text = refusal_json(refusal).to_string();
            refuse(served, sink, text, CLOSE_NORMAL).await
        }
        Err(ConnectError::Broken) => {
            close(served, sink, CLOSE_BROKEN).await;
            None
        }
    }
}

/// Waits for the hello, within the time limit; with its `traceparent` when one fits.
async fn first_hello(
    served: &Served,
    stream: &mut SplitStream<WebSocket>,
) -> Result<(Greeting, Option<TraceParent>), String> {
    let first = tokio::time::timeout(served.limits.hello_timeout, stream.next()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return Err(problem_text("message", "expected a hello as text, in time"));
    };
    match read_client_frame(text.as_str()) {
        Ok(ClientFrame::Hello(greeting)) => Ok((greeting, of_hello(text.as_str()))),
        Ok(ClientFrame::Command(_) | ClientFrame::Sync(_)) => Err(problem_text(
            "message.kind",
            "expected open or attach first",
        )),
        Err(problem) => Err(problem_json(&problem).to_string()),
    }
}

/// A problem as the text of a message.
fn problem_text(path: &str, problem: &str) -> String {
    problem_json(&JsonProblem::new(path, problem)).to_string()
}

/// A message the hub answers itself: its ask and what it says.
enum Own {
    /// Parts lost on the device.
    Lost((u64, crate::device_lost::LostOnDevice)),
    /// The device's stats.
    Stats((u64, crate::nadi::stats::DeviceStats)),
}

/// A message the hub answers itself, or where it does not fit; `None` for any other.
fn own(text: &str) -> Option<Result<Own, JsonProblem>> {
    if let Some(lost) = crate::device_lost::read(text) {
        return Some(lost.map(Own::Lost));
    }
    crate::nadi::stats::read(text).map(|stats| stats.map(Own::Stats))
}

/// One message of the socket, as the reading half sees it, with the marks of a cut or a message
/// the hub answers itself.
fn read(
    message: Result<Message, axum::Error>,
) -> (Read, Option<crate::marks::PartMark>, Option<Own>) {
    if let Ok(Message::Text(text)) = &message
        && let Some(own) = own(text.as_str())
    {
        return match own {
            Ok(own) => (Read::Nothing, None, Some(own)),
            Err(problem) => (
                Read::Problem(problem_json(&problem).to_string()),
                None,
                None,
            ),
        };
    }
    let read = match message {
        Ok(Message::Text(text)) => match read_client_frame_marked(text.as_str()) {
            Ok((ClientFrame::Command(command), mark)) => {
                return (Read::Command(command), mark, None);
            }
            Ok((ClientFrame::Sync(ask), _)) => Read::Sync(ask),
            Ok((ClientFrame::Hello(_), _)) => {
                Read::Problem(problem_text("message.kind", "a session has one hello"))
            }
            Err(problem) => Read::Problem(problem_json(&problem).to_string()),
        },
        Ok(Message::Binary(bytes)) => match read_binary_sound(&bytes) {
            Ok(command) => Read::Command(command),
            Err(problem) => Read::Problem(problem_json(&problem).to_string()),
        },
        Ok(Message::Ping(_) | Message::Pong(_)) => Read::Nothing,
        Ok(Message::Close(_)) | Err(_) => Read::Leave,
    };
    (read, None, None)
}

/// Writes what the pump gives as text messages, each within the send limit, and pings the client
/// every `websocket_ping`; the sink and the code to close it with. It stops when the pump does,
/// when a send fails or is late, after a problem, or when the client sent nothing (`heard` still
/// false) since the last ping.
async fn write(
    served: Arc<Served>,
    mut sink: Sink,
    mut out: mpsc::Receiver<Outgoing>,
    heard: Arc<AtomicBool>,
) -> (Sink, u16) {
    let mut pings = pinger(served.options.websocket_ping);
    let mut ending = CLOSE_NORMAL;
    loop {
        let done = match next(&mut out, &mut pings).await {
            Next::Out(Some(outgoing)) => {
                if matches!(outgoing, Outgoing::Message(ServerMessage::GoAway { .. })) {
                    ending = CLOSE_RESTART;
                }
                forward(&served, &mut sink, outgoing).await
            }
            Next::Out(None) => Some(ending),
            Next::Ping => ping(&served, &mut sink, &heard).await,
        };
        if let Some(code) = done {
            return (sink, code);
        }
    }
}

/// What the writer does next.
enum Next {
    /// Writes this, or closes when the pump stopped.
    Out(Option<Outgoing>),
    /// Pings.
    Ping,
}

/// Waits for the pump's next thing or the next ping.
async fn next(out: &mut mpsc::Receiver<Outgoing>, pings: &mut tokio::time::Interval) -> Next {
    tokio::select! {
        outgoing = out.recv() => Next::Out(outgoing),
        _ = pings.tick() => Next::Ping,
    }
}

/// The shortest time between pings.
const PING_MIN: Duration = Duration::from_millis(10);

/// Ticks every `every` (at least [`PING_MIN`]), the first after one period.
fn pinger(every: Duration) -> tokio::time::Interval {
    let every = every.max(PING_MIN);
    let now = tokio::time::Instant::now();
    let first = now.checked_add(every).unwrap_or(now);
    let mut pings = tokio::time::interval_at(first, every);
    pings.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    pings
}

/// Closes a socket that sent nothing since the last ping, or pings it; the code to close with.
async fn ping(served: &Served, sink: &mut Sink, heard: &AtomicBool) -> Option<u16> {
    if !heard.swap(false, Ordering::Relaxed) {
        return Some(CLOSE_GONE);
    }
    let sent = send_within(served, sink, Message::Ping(Bytes::new())).await;
    (!sent).then_some(CLOSE_NORMAL)
}

/// Sends one thing of the pump as text; the code to close with when the socket must close.
async fn forward(served: &Served, sink: &mut Sink, outgoing: Outgoing) -> Option<u16> {
    let (text, code) = match outgoing {
        Outgoing::Message(message) => {
            let mut value = server_json(&message);
            crate::sankshep::announce(served, &mut value);
            (value.to_string(), CLOSE_NORMAL)
        }
        Outgoing::Marked(message, mark) => {
            let mut value = server_json(&message);
            crate::marks::add(&mut value, &mark);
            (value.to_string(), CLOSE_NORMAL)
        }
        Outgoing::Synced(ask) => (synced_json(ask).to_string(), CLOSE_NORMAL),
        Outgoing::Problem(problem) => (problem, CLOSE_INVALID),
    };
    let sent = send_within(served, sink, Message::Text(text.into())).await;
    (!sent || code == CLOSE_INVALID).then_some(code)
}

/// Sends one message within the send limit; whether it went.
async fn send_within(served: &Served, sink: &mut Sink, message: Message) -> bool {
    let sent = tokio::time::timeout(served.limits.send_timeout, sink.send(message)).await;
    matches!(sent, Ok(Ok(())))
}

/// Sends one text message and closes; there is no link.
async fn refuse(served: &Served, sink: &mut Sink, text: String, code: u16) -> Option<Link> {
    let sending = sink.send(Message::Text(text.into()));
    let _sent = tokio::time::timeout(served.limits.send_timeout, sending).await;
    close(served, sink, code).await;
    None
}

/// Closes the socket with a code, within the send limit.
async fn close(served: &Served, sink: &mut Sink, code: u16) {
    let frame = CloseFrame {
        code,
        reason: Utf8Bytes::from_static(""),
    };
    let closing = sink.send(Message::Close(Some(frame)));
    let _closed = tokio::time::timeout(served.limits.send_timeout, closing).await;
}
