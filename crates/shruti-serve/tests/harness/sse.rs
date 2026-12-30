//! A client of server-sent events with HTTP commands, over HTTP/1.1 or HTTP/2, plain or TLS.

use http_body_util::BodyExt as _;
use hyper::body::Incoming as Body;
use shruti_core::Settings;
use shruti_server::{ClientMessage, Hello, Refusal, ServerMessage};
use tokio::sync::mpsc;

use super::client::{Incoming, Wire};
use super::decode::{In, json};
use super::encode::{command_json, hello_json, sync_json};
use super::net::{Http, Target, text};

/// A session's requests.
pub struct SseWire {
    pub http: Http,
    pub bearer: String,
    pub session: String,
    pub known: Vec<Settings>,
}

impl SseWire {
    /// The path of one of the session's resources.
    fn path(&self, rest: &str) -> String {
        format!("/v1/sessions/{}{rest}", self.session)
    }

    pub async fn command(&mut self, message: &ClientMessage) -> Vec<ServerMessage> {
        let body = command_json(message).to_string().into_bytes();
        let path = self.path("/commands");
        let response = self
            .http
            .send("POST", &path, &self.bearer, body, None)
            .await;
        let status = response.status();
        let body = text(response).await;
        if status != 200 {
            return Vec::new();
        }
        match json(&serde_json::from_str(&body).unwrap(), &self.known) {
            In::Message(message) => vec![message],
            In::Synced(_) | In::Refused(_) => Vec::new(),
        }
    }

    pub async fn sync(&mut self, ask: u64) -> bool {
        let body = sync_json(ask).to_string().into_bytes();
        let path = self.path("/commands");
        let response = self
            .http
            .send("POST", &path, &self.bearer, body, None)
            .await;
        response.status() == 202
    }

    pub async fn leave(&mut self) {
        let path = self.path("");
        let _status = self
            .http
            .send("DELETE", &path, &self.bearer, Vec::new(), None)
            .await;
    }

    /// Opens the session's stream, after event `last` when given.
    pub async fn stream(&mut self, last: Option<u64>) -> mpsc::UnboundedReceiver<Incoming> {
        let path = self.path("/events");
        let response = self
            .http
            .send("GET", &path, &self.bearer, Vec::new(), last)
            .await;
        assert_eq!(response.status(), 200, "the stream opens");
        read_events(response.into_body(), self.known.clone())
    }
}

/// Reads server-sent events into messages.
fn read_events(mut body: Body, known: Vec<Settings>) -> mpsc::UnboundedReceiver<Incoming> {
    let (out, incoming) = mpsc::unbounded_channel();
    drop(tokio::spawn(async move {
        let mut pending = String::new();
        while let Some(Ok(frame)) = body.frame().await {
            let Ok(data) = frame.into_data() else {
                continue;
            };
            pending.push_str(std::str::from_utf8(&data).unwrap());
            while let Some(end) = pending.find("\n\n") {
                let block: String = pending.drain(..end + 2).collect();
                let data: Vec<&str> = block
                    .lines()
                    .filter_map(|line| line.strip_prefix("data:"))
                    .map(|line| line.strip_prefix(' ').unwrap_or(line))
                    .collect();
                if !data.is_empty() {
                    let value = serde_json::from_str(&data.join("\n")).unwrap();
                    let _gone = out.send(Incoming::In(json(&value, &known)));
                }
            }
        }
        let _gone = out.send(Incoming::End);
    }));
    incoming
}

/// Polls the session's events, passing the last event it has, until the session ends.
/// The first poll (`wait=0`) is made before this returns, so the session's poll stream exists
/// before the client sends a sync.
async fn poll_events(
    target: Target,
    bearer: String,
    session: String,
    known: Vec<Settings>,
) -> mpsc::UnboundedReceiver<Incoming> {
    let (out, incoming) = mpsc::unbounded_channel();
    let mut http = Http::new(target).await;
    let first = format!("/v1/sessions/{session}/events?after=0&wait=0");
    let response = http.send("GET", &first, &bearer, Vec::new(), None).await;
    assert_eq!(response.status(), 200, "the first poll");
    let value: serde_json::Value = serde_json::from_str(&text(response).await).unwrap();
    let mut last = 0_u64;
    for message in value["messages"].as_array().unwrap() {
        let decoded = json(message, &known);
        match &decoded {
            In::Message(ServerMessage::Event(event)) => last = event.seq.0,
            In::Message(ServerMessage::Snapshot { latest, .. }) => last = latest.0,
            _ => {}
        }
        let _gone = out.send(Incoming::In(decoded));
    }
    drop(tokio::spawn(async move {
        loop {
            let path = format!("/v1/sessions/{session}/events?after={last}&wait=5");
            let response = http.send("GET", &path, &bearer, Vec::new(), None).await;
            if response.status() != 200 {
                break;
            }
            let value: serde_json::Value = serde_json::from_str(&text(response).await).unwrap();
            let mut closed = false;
            for message in value["messages"].as_array().unwrap() {
                let decoded = json(message, &known);
                match &decoded {
                    In::Message(ServerMessage::Event(event)) => last = event.seq.0,
                    In::Message(ServerMessage::Snapshot { latest, .. }) => last = latest.0,
                    In::Message(ServerMessage::Closed(_) | ServerMessage::GoAway { .. }) => {
                        closed = true;
                    }
                    _ => {}
                }
                let _gone = out.send(Incoming::In(decoded));
            }
            if closed {
                break;
            }
        }
        let _gone = out.send(Incoming::End);
    }));
    incoming
}

/// Begins a session with its hello and opens its stream.
pub async fn open(
    target: Target,
    bearer: &str,
    hello: &Hello,
    (known, long_poll): (&[Settings], bool),
) -> Result<(Wire, mpsc::UnboundedReceiver<Incoming>, Vec<ServerMessage>), Refusal> {
    let mut http = Http::new(target).await;
    let body = hello_json(hello).to_string().into_bytes();
    let response = http.send("POST", "/v1/sessions", bearer, body, None).await;
    let status = response.status();
    let value: serde_json::Value = serde_json::from_str(&text(response).await).unwrap();
    if status != 201 {
        match json(&value, known) {
            In::Refused(refusal) => return Err(refusal),
            other => panic!("not a refusal: {other:?}"),
        }
    }
    let In::Message(welcome) = json(&value["welcome"], known) else {
        panic!("no welcome");
    };
    let mut wire = SseWire {
        http,
        bearer: bearer.to_owned(),
        session: value["session"].as_str().unwrap().to_owned(),
        known: known.to_vec(),
    };
    let incoming = if long_poll {
        poll_events(
            target,
            wire.bearer.clone(),
            wire.session.clone(),
            wire.known.clone(),
        )
        .await
    } else {
        wire.stream(None).await
    };
    Ok((Wire::Sse(wire), incoming, vec![welcome]))
}
