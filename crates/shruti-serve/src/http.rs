//! Server-sent events with HTTP, over HTTP/1.1 or HTTP/2:
//!
//! - `POST /v1/sessions` with a hello: `201 { session, welcome }`, or the refusal.
//! - `GET /v1/sessions/{session}/events`: the hub's messages as `text/event-stream`, one JSON
//!   message per event; an event message carries its `seq` as the SSE `id`. With
//!   `Last-Event-ID: n` the session attaches again after event `n` (a resume) and the stream
//!   begins with a new welcome; a snapshot carries its `latest` as the `id`. A session has one
//!   stream at a time: a second replaces the first, whose stream ends. A resume the hub refuses
//!   ends the session (its status says why: 403, 404, 409 or 503), and the client opens a new one.
//! - `POST /v1/sessions/{session}/commands` with a command: the response holds its `answer`,
//!   `notAllowed`, or `closed` (410). With `{ kind: "sync", ask }` the stream gets `synced`.
//! - `POST /v1/sessions/{session}/sound` with a binary sound message, as on WebSocket.
//! - `DELETE /v1/sessions/{session}`: leave.
//! - `GET /v1/describe`: what a client needs to know before it opens a dictation.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use shruti_core::Seq;
use shruti_json::reader::JsonProblem;
use shruti_server::{Caller, ClientMessage, Hello, Refusal, SendError, ServerMessage};
use tokio::sync::mpsc;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::ReceiverStream;

use crate::json::{
    ClientFrame, close_reason_name, description_json, problem_json, read_binary_sound,
    read_client_frame, refusal_json, server_json, synced_json,
};
use crate::link::{ConnectError, Link};
use crate::pump::{Control, Outgoing, Pump};
use crate::served::{CONTROL_MESSAGES_MAX, Served, Who};
use crate::sessions::{HttpSession, KeepError, Streaming};

/// How often an idle stream sends a comment, so proxies keep it open.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// The extractors every request of this transport has.
type Shared = State<Arc<Served>>;

/// `GET /v1/describe`.
pub async fn describe(State(served): Shared, Who(caller): Who) -> Response {
    if caller.is_none() {
        return reply(StatusCode::FORBIDDEN, &refusal_json(Refusal::NotAllowed));
    }
    reply(StatusCode::OK, &description_json(&served.hub.describe()))
}

/// `POST /v1/sessions`: begins a session. An unknown caller is refused before its body is read.
/// The hello's `traceparent`, or else the request's `traceparent` header, is the dictation's
/// trace when it fits.
pub async fn open(
    State(served): Shared,
    Who(caller): Who,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(caller) = caller else {
        return refused(Refusal::NotAllowed);
    };
    let greeting = match frame(&body) {
        Ok(ClientFrame::Hello(greeting)) => greeting,
        Ok(ClientFrame::Command(_) | ClientFrame::Sync(_)) => {
            return problem("message.kind", "expected open or attach");
        }
        Err(response) => return response,
    };
    let caller = greeting.caller(caller);
    let resumed = crate::nadi::resumes_speaker(&greeting.hello);
    let link = match Link::connect_with(&served.hub, caller.clone(), greeting.hello, greeting.join)
        .await
    {
        Ok(link) => {
            crate::nadi::greeted(&served, &link, trace_of(&headers, &body), resumed);
            link
        }
        Err(ConnectError::Refused(refusal)) => return refused(refusal),
        Err(ConnectError::Broken) => return broken(),
    };
    let welcome = link.pull();
    match served.sessions.keep(&caller, link) {
        Ok(id) => {
            let mut welcome = welcome.as_ref().map_or(Value::Null, server_json);
            crate::sankshep::announce(&served, &mut welcome);
            reply(
                StatusCode::CREATED,
                &json!({ "session": id, "welcome": welcome }),
            )
        }
        Err(KeepError::Full) => refused(Refusal::OverLimit {
            limit: "http_sessions_max",
        }),
        Err(KeepError::NoId) => refused(Refusal::NoId),
    }
}

/// The trace of a hello: its `traceparent`, or the request's header.
fn trace_of(headers: &HeaderMap, body: &[u8]) -> Option<crate::nadi::trace::TraceParent> {
    std::str::from_utf8(body)
        .ok()
        .and_then(crate::nadi::trace::of_hello)
        .or_else(|| {
            headers
                .get("traceparent")
                .and_then(|value| value.to_str().ok())
                .and_then(crate::nadi::trace::TraceParent::parse)
        })
}

/// `GET /v1/sessions/{session}/events`: the session's stream.
pub async fn events(
    State(served): Shared,
    Who(caller): Who,
    Path(id): Path<String>,
    parts: Parts,
) -> Response {
    let Some(session) = find(&served, caller.as_ref(), &id) else {
        return gone();
    };
    if let Some(query) = crate::poll::wanted(&parts.uri) {
        return crate::poll::poll(&served, &id, &session, query).await;
    }
    let resume = parts
        .headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Seq);
    let out_in = match replace_stream(&served, &id, &session, resume).await {
        Ok(out_in) => out_in,
        Err(response) => return response,
    };
    let active = Arc::clone(&session);
    let offers = served.sankshep.get().is_some();
    let stream = ReceiverStream::new(out_in).map(move |outgoing| {
        active.touch();
        Ok::<Event, Infallible>(sse(outgoing, offers))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response()
}

/// Replaces the session's stream with a new one, after a resume when one is asked for: the old
/// pump stops first, and the stream's lock is held throughout, so a session never has two.
async fn replace_stream(
    served: &Served,
    id: &str,
    session: &HttpSession,
    resume: Option<Seq>,
) -> Result<mpsc::Receiver<Outgoing>, Response> {
    let mut stream = session.stream.lock().await;
    if let Some(old) = stream.take() {
        old.stop(Control::Stop).await;
    }
    if let Some(received) = resume {
        reattach(served, id, session, received).await?;
    }
    let (streaming, out_in) = start_stream(served, session).await?;
    *stream = Some(streaming);
    Ok(out_in)
}

/// Starts a pump on the session's link: the stream's handle and what it writes.
pub(crate) async fn start_stream(
    served: &Served,
    session: &HttpSession,
) -> Result<(Streaming, mpsc::Receiver<Outgoing>), Response> {
    let Some(link) = session.link.lock().await.clone() else {
        return Err(gone());
    };
    let (control, control_in) = mpsc::channel(CONTROL_MESSAGES_MAX);
    let (out, out_in) = mpsc::channel(served.limits.channel_messages_max);
    let pump = Pump {
        link,
        control: control_in,
        out,
        shutdown: served.shutdown.clone(),
        marks: std::sync::Arc::clone(&served.marks),
    };
    let pumping = tokio::spawn(pump.run(served.pump_settings(false)));
    let streaming = Streaming {
        control,
        pumping,
        poll: None,
    };
    Ok((streaming, out_in))
}

/// Detaches the session's client and attaches it again after event `received`, with the same
/// dictation, role and caller (the person it acts for included). A command still under way holds
/// the old session a moment longer; a speaker that attaches again in that moment is refused as
/// present, and the client retries. A refused or broken resume ends the HTTP session: its old
/// hub session is gone already, so the client must open a new one.
pub(crate) async fn reattach(
    served: &Served,
    id: &str,
    session: &HttpSession,
    received: Seq,
) -> Result<(), Response> {
    let mut link = session.link.lock().await;
    let hello = link
        .as_ref()
        .and_then(Link::session)
        .map(|hub_session| Hello::Attach {
            dictation: hub_session.dictation().clone(),
            role: hub_session.role(),
            received,
        });
    let (Some(old), Some(hello)) = (link.take(), hello) else {
        let _ended = served.sessions.forget(id);
        return Err(gone());
    };
    old.leave().await;
    match Link::connect(&served.hub, session.caller.clone(), hello).await {
        Ok(new) => {
            *link = Some(new);
            Ok(())
        }
        Err(why) => {
            let _ended = served.sessions.forget(id);
            Err(match why {
                ConnectError::Refused(refusal) => refused(refusal),
                ConnectError::Broken => broken(),
            })
        }
    }
}

/// One thing of the stream as a server-sent event; a welcome offers Sankshep when the hub does.
fn sse(outgoing: Outgoing, offers: bool) -> Event {
    match outgoing {
        Outgoing::Message(message) => {
            let mut value = server_json(&message);
            if offers {
                crate::sankshep::offer(&mut value);
            }
            let event = Event::default().data(value.to_string());
            if let ServerMessage::Event(happened) = &message {
                event.id(happened.seq.0.to_string())
            } else if let ServerMessage::Snapshot { latest, .. } = &message {
                event.id(latest.0.to_string())
            } else {
                event
            }
        }
        Outgoing::Marked(message, mark) => {
            let mut value = server_json(&message);
            crate::marks::add(&mut value, &mark);
            let event = Event::default().data(value.to_string());
            if let ServerMessage::Event(happened) = &message {
                event.id(happened.seq.0.to_string())
            } else {
                event
            }
        }
        Outgoing::Synced(ask) => Event::default().data(synced_json(ask).to_string()),
        Outgoing::Problem(problem) => Event::default().data(problem),
    }
}

/// `POST /v1/sessions/{session}/commands`: a command or a sync.
pub async fn command(
    State(served): Shared,
    Who(caller): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let Some(session) = find(&served, caller.as_ref(), &id) else {
        return gone();
    };
    if let Some(answered) = own(&served, (&id, &session), &body).await {
        return answered;
    }
    match frame_marked(&body) {
        Ok((ClientFrame::Command(message), mark)) => {
            if let Some(mark) = mark {
                keep_mark(&served, &session, mark).await;
            }
            send(&served, &id, &session, message).await
        }
        Ok((ClientFrame::Sync(ask), _)) => sync(&session, ask).await,
        Ok((ClientFrame::Hello(_), _)) => problem("message.kind", "a session has one hello"),
        Err(response) => response,
    }
}

/// A message the hub answers itself (`lostOnDevice`, `stats`) or decodes first (a Sankshep
/// sound), or where it does not fit; `None` for any other.
async fn own(
    served: &Served,
    (id, session): (&str, &HttpSession),
    body: &[u8],
) -> Option<Response> {
    let text = std::str::from_utf8(body).ok()?;
    if let Some(sound) = crate::sankshep::read(text) {
        return Some(crate::sankshep::over_http(served, id, session, sound).await);
    }
    if let Some(lost) = crate::device_lost::read(text) {
        return Some(match lost {
            Ok((ask, lost)) => lost_on_device(served, session, ask, lost).await,
            Err(wrong) => reply(StatusCode::BAD_REQUEST, &problem_json(&wrong)),
        });
    }
    let stats = crate::nadi::stats::read(text)?;
    Some(match stats {
        Ok((ask, stats)) => device_stats(served, session, ask, stats).await,
        Err(wrong) => reply(StatusCode::BAD_REQUEST, &problem_json(&wrong)),
    })
}

/// A report of parts lost on the client's device: the hub answers it itself.
async fn lost_on_device(
    served: &Served,
    session: &HttpSession,
    ask: u64,
    lost: crate::device_lost::LostOnDevice,
) -> Response {
    let held = session.link.lock().await;
    let Some(link) = held.as_ref() else {
        return gone();
    };
    let answer = crate::device_lost::take(served, link, ask, lost);
    drop(held);
    reply(StatusCode::OK, &server_json(&answer))
}

/// A device's stats: the hub answers them itself.
async fn device_stats(
    served: &Served,
    session: &HttpSession,
    ask: u64,
    stats: crate::nadi::stats::DeviceStats,
) -> Response {
    let held = session.link.lock().await;
    let Some(link) = held.as_ref() else {
        return gone();
    };
    let answer = crate::nadi::take_stats(served, link, ask, stats);
    drop(held);
    reply(StatusCode::OK, &server_json(&answer))
}

/// Keeps what a `cut` said about its part, for the dictation of the session.
async fn keep_mark(served: &Served, session: &HttpSession, mark: crate::marks::PartMark) {
    let link = session.link.lock().await.clone();
    if let Some(dictation) = link
        .as_ref()
        .and_then(Link::session)
        .map(|hub_session| hub_session.dictation().as_str().to_owned())
    {
        served.marks.keep(&dictation, mark);
    }
}

/// `POST /v1/sessions/{session}/sound`: a binary sound message.
pub async fn sound(
    State(served): Shared,
    Who(caller): Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let Some(session) = find(&served, caller.as_ref(), &id) else {
        return gone();
    };
    match read_binary_sound(&body) {
        Ok(message) => send(&served, &id, &session, message).await,
        Err(wrong) => reply(StatusCode::BAD_REQUEST, &problem_json(&wrong)),
    }
}

/// `DELETE /v1/sessions/{session}`: leaves.
pub async fn leave(State(served): Shared, Who(caller): Who, Path(id): Path<String>) -> Response {
    let Some(_session) = find(&served, caller.as_ref(), &id) else {
        return gone();
    };
    if let Some(session) = served.sessions.forget(&id) {
        session.stop_stream(Control::Leave).await;
        let link = session.link.lock().await.take();
        if let Some(link) = link {
            // Answered once the client is detached, so it may attach again at once.
            link.leave().await;
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

/// Sends a command and answers with what the core said.
pub(crate) async fn send(
    served: &Served,
    id: &str,
    session: &HttpSession,
    message: ClientMessage,
) -> Response {
    let ask = message.ask;
    // The session's link stays locked while its command runs, so a resume waits for it and then
    // detaches the old session cleanly: commands of one client go one at a time anyway.
    let held = session.link.lock().await;
    let Some(link) = held.as_ref() else {
        return gone();
    };
    let sent = served.send(link, message).await;
    drop(held);
    match sent {
        Ok(answer) => reply(
            StatusCode::OK,
            &server_json(&ServerMessage::Answer { ask, answer }),
        ),
        Err(SendError::NotAllowed { role: _ }) => reply(
            StatusCode::OK,
            &server_json(&ServerMessage::NotAllowed { ask }),
        ),
        Err(SendError::Closed(reason)) => {
            // The session stays until the client takes its closing message or leaves.
            let _id = id;
            let closed = json!({ "kind": "closed", "reason": close_reason_name(reason) });
            reply(StatusCode::GONE, &closed)
        }
        // A refusal added to shruti-server after this crate: the command was not taken.
        Err(_) => reply(
            StatusCode::OK,
            &server_json(&ServerMessage::NotAllowed { ask }),
        ),
    }
}

/// Asks the stream for `synced` after everything queued now.
async fn sync(session: &HttpSession, ask: u64) -> Response {
    let control = session
        .stream
        .lock()
        .await
        .as_ref()
        .map(|open| open.control.clone());
    match control {
        Some(control) if control.send(Control::Sync(ask)).await.is_ok() => {
            StatusCode::ACCEPTED.into_response()
        }
        Some(_) | None => problem("session", "no stream is open to carry the sync"),
    }
}

/// The session, if the caller is known and is the principal that opened it. The session keeps
/// the whole caller of its hello, the person it acts for included.
fn find(served: &Served, caller: Option<&Caller>, id: &str) -> Option<Arc<HttpSession>> {
    served.sessions.find(id, &caller?.principal)
}

/// Reads a request's body as one client message, with what a `cut` says about its part.
fn frame_marked(body: &Bytes) -> Result<(ClientFrame, Option<crate::marks::PartMark>), Response> {
    let text =
        std::str::from_utf8(body).map_err(|_bad| problem("message", "expected UTF-8 text"))?;
    crate::json::read_client_frame_marked(text)
        .map_err(|wrong| reply(StatusCode::BAD_REQUEST, &problem_json(&wrong)))
}

/// Reads a request's body as one client message.
fn frame(body: &Bytes) -> Result<ClientFrame, Response> {
    let text =
        std::str::from_utf8(body).map_err(|_bad| problem("message", "expected UTF-8 text"))?;
    read_client_frame(text).map_err(|wrong| reply(StatusCode::BAD_REQUEST, &problem_json(&wrong)))
}

/// A refused hello, with the status that fits it.
pub(crate) fn refused(refusal: Refusal) -> Response {
    let status = match refusal {
        Refusal::NotAllowed => StatusCode::FORBIDDEN,
        Refusal::UnknownProfile | Refusal::Gone => StatusCode::NOT_FOUND,
        Refusal::SpeakerPresent => StatusCode::CONFLICT,
        Refusal::OverLimit { .. }
        | Refusal::NoId
        | Refusal::JournalFailed
        | Refusal::Draining { .. } => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    let response = reply(status, &refusal_json(refusal));
    if let Refusal::Draining { retry_after_ms } = refusal {
        return with_retry_after(response, retry_after_ms);
    }
    response
}

/// A response with `Retry-After` in whole seconds (at least 1), for a hub that drains.
fn with_retry_after(mut response: Response, retry_after_ms: u64) -> Response {
    let seconds = retry_after_ms.div_ceil(1_000).max(1);
    if let Ok(value) = axum::http::HeaderValue::from_str(&seconds.to_string()) {
        let _old = response
            .headers_mut()
            .insert(axum::http::header::RETRY_AFTER, value);
    }
    response
}

/// No such session for this caller.
pub(crate) fn gone() -> Response {
    let message = problem_json(&JsonProblem::new(
        "session",
        "no such session for this caller",
    ));
    reply(StatusCode::NOT_FOUND, &message)
}

/// The hub's call broke.
pub(crate) fn broken() -> Response {
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// A request that does not fit the protocol.
fn problem(path: &str, what: &str) -> Response {
    reply(
        StatusCode::BAD_REQUEST,
        &problem_json(&JsonProblem::new(path, what)),
    )
}

/// A JSON response.
pub(crate) fn reply(status: StatusCode, body: &Value) -> Response {
    let headers = [(axum::http::header::CONTENT_TYPE, "application/json")];
    (status, headers, body.to_string()).into_response()
}
