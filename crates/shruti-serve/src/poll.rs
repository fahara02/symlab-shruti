//! Long polling over plain HTTP, for clients that can hold neither a WebSocket nor a stream of
//! server-sent events: `GET /v1/sessions/{session}/events?after=<seq>&wait=<seconds>` answers
//! with the messages queued now, or waits for the first one at most `wait` seconds (30 at most).
//! `after` is the last event the client has: when it is not the last one this session handed
//! out (a response was lost), the session attaches again after it, so no event is lost or
//! doubled. Commands and syncs go by `POST …/commands`, as with server-sent events.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::http::{StatusCode, Uri};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use shruti_core::Seq;
use shruti_server::ServerMessage;
use tokio::sync::Mutex;
use tokio::sync::mpsc::Receiver;

use crate::http::{reattach, reply, start_stream};
use crate::json::{server_json, synced_json};
use crate::pump::{Control, Outgoing};
use crate::served::Served;
use crate::sessions::HttpSession;

/// The longest wait of one poll.
pub const POLL_WAIT_MAX: Duration = Duration::from_secs(30);

/// The query of a poll.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub(crate) struct PollQuery {
    /// The last event the client has.
    pub after: Option<u64>,
    /// How long to wait for a first message, in seconds.
    pub wait: Option<u64>,
}

/// The poll a request asks for, if it asks for one (`after` or `wait` in its query).
#[must_use]
pub(crate) fn wanted(uri: &Uri) -> Option<PollQuery> {
    let query: PollQuery = axum::extract::Query::try_from_uri(uri).ok()?.0;
    (query.after.is_some() || query.wait.is_some()).then_some(query)
}

/// Answers one poll. A poll is activity: a polling session is kept only while its client polls.
pub(crate) async fn poll(
    served: &Served,
    id: &str,
    session: &HttpSession,
    query: PollQuery,
) -> Response {
    let receiver = match receiver(served, id, session, query.after).await {
        Ok(receiver) => receiver,
        Err(response) => return response,
    };
    let wait = query
        .wait
        .map_or(Duration::ZERO, Duration::from_secs)
        .min(POLL_WAIT_MAX);
    let (messages, ended) = take(&mut *receiver.lock().await, wait, served).await;
    session.touch();
    note_delivered(session, &messages);
    let values: Vec<Value> = messages.iter().map(value).collect();
    let status = if ended && values.is_empty() {
        StatusCode::GONE
    } else {
        StatusCode::OK
    };
    reply(status, &json!({ "messages": values }))
}

/// Notes the last event handed out.
fn note_delivered(session: &HttpSession, messages: &[Outgoing]) {
    for message in messages {
        let seq = match message {
            Outgoing::Message(ServerMessage::Event(event))
            | Outgoing::Marked(ServerMessage::Event(event), _) => event.seq.0,
            Outgoing::Message(ServerMessage::Snapshot { latest, .. }) => latest.0,
            Outgoing::Message(_)
            | Outgoing::Marked(..)
            | Outgoing::Synced(_)
            | Outgoing::Problem(_) => continue,
        };
        session.delivered.store(seq, Ordering::Relaxed);
    }
}

/// The receiver of the session's poll stream: the one open now, or a new one that replaces any
/// other stream. When `after` is not the last event this session handed out (a response was
/// lost on the way), the session attaches again after it first. The stream's lock is held
/// throughout, so a session never has two streams.
async fn receiver(
    served: &Served,
    id: &str,
    session: &HttpSession,
    after: Option<u64>,
) -> Result<Arc<Mutex<Receiver<Outgoing>>>, Response> {
    let lost = after.filter(|after| *after != session.delivered.load(Ordering::Relaxed));
    let mut stream = session.stream.lock().await;
    let current = stream.as_ref().and_then(|open| open.poll.clone());
    if let (None, Some(receiver)) = (lost, current) {
        return Ok(receiver);
    }
    if let Some(old) = stream.take() {
        old.stop(Control::Stop).await;
    }
    if let Some(after) = lost {
        reattach(served, id, session, Seq(after)).await?;
        session.delivered.store(after, Ordering::Relaxed);
    }
    let (mut streaming, out) = start_stream(served, session).await?;
    let receiver = Arc::new(Mutex::new(out));
    streaming.poll = Some(Arc::clone(&receiver));
    *stream = Some(streaming);
    Ok(receiver)
}

/// Everything queued now, or the first message within `wait` and what came with it; and
/// whether the stream has ended.
async fn take(
    receiver: &mut Receiver<Outgoing>,
    wait: Duration,
    served: &Served,
) -> (Vec<Outgoing>, bool) {
    let mut messages = Vec::new();
    let first = match receiver.try_recv() {
        Ok(first) => Some(first),
        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return (messages, true),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
            match tokio::time::timeout(wait, receiver.recv()).await {
                Ok(Some(first)) => Some(first),
                Ok(None) => return (messages, true),
                Err(_waited) => None,
            }
        }
    };
    messages.extend(first);
    let most = served.limits.channel_messages_max;
    while messages.len() < most {
        let Ok(next) = receiver.try_recv() else { break };
        messages.push(next);
    }
    (messages, false)
}

/// One message as JSON.
fn value(outgoing: &Outgoing) -> Value {
    match outgoing {
        Outgoing::Message(message) => server_json(message),
        Outgoing::Marked(message, mark) => {
            let mut value = server_json(message);
            crate::marks::add(&mut value, mark);
            value
        }
        Outgoing::Synced(ask) => synced_json(*ask),
        Outgoing::Problem(problem) => serde_json::from_str(problem).unwrap_or(Value::Null),
    }
}
