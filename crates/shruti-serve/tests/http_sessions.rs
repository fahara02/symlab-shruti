//! The life of an HTTP session: a client that drops its stream or stops polling does not keep
//! its dictation, a resume keeps the person a service acts for, a refused resume ends the
//! session, a session has one stream at a time, and a snapshot carries its number as the
//! stream's `id`.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm
)]

mod harness;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use harness::encode::command_json;
use harness::net::{Http, Target, Version, text};
use harness::raw;
use harness::server::{BearerIsPrincipal, Custom, TestServer, runtime, start_custom};
use serde_json::{Value, json};
use shruti_core::DurationMs;
use shruti_serve::TransportLimits;
use shruti_server::contract::fixture::{
    Fixture, PROFILE, RESUME_SECONDS, focus_on_notes, hub_settings, say,
};
use shruti_server::{Caller, ClientMessage, DictationId, Role};
use tokio::runtime::Runtime;

/// A server on the fixture's hub with these limits, ticking on the fixture's clock.
fn serve(runtime: &Runtime, fixture: &Fixture, limits: TransportLimits) -> TestServer {
    let custom = Custom {
        limits,
        ticker: Some(Arc::new(fixture.clock.clone())),
        ..Custom::new(Arc::new(BearerIsPrincipal))
    };
    start_custom(runtime, &fixture.hub, custom)
}

/// Limits with a short idle time for HTTP sessions.
fn quick_idle() -> TransportLimits {
    TransportLimits {
        http_idle: Duration::from_millis(300),
        ..TransportLimits::default()
    }
}

/// `POST /v1/sessions` with a hello: the status and the JSON answer.
async fn open(address: SocketAddr, bearer: &str, hello: &Value) -> (u16, Value) {
    let target = Target {
        address,
        version: Version::One,
        tls: false,
    };
    let mut http = Http::new(target).await;
    let body = hello.to_string().into_bytes();
    let response = http.send("POST", "/v1/sessions", bearer, body, None).await;
    let status = response.status().as_u16();
    let answer = serde_json::from_str(&text(response).await).unwrap_or(Value::Null);
    (status, answer)
}

/// Any request on the HTTP/1.1 client: the status and the body.
async fn request(address: SocketAddr, method: &str, path: &str, body: Vec<u8>) -> (u16, String) {
    request_as(address, "speaker", (method, path), body).await
}

/// Any request as a principal.
async fn request_as(
    address: SocketAddr,
    bearer: &str,
    (method, path): (&str, &str),
    body: Vec<u8>,
) -> (u16, String) {
    let target = Target {
        address,
        version: Version::One,
        tls: false,
    };
    let mut http = Http::new(target).await;
    let response = http.send(method, path, bearer, body, None).await;
    (response.status().as_u16(), text(response).await)
}

fn open_speaker() -> Value {
    json!({ "kind": "open", "profile": PROFILE, "role": "speaker" })
}

/// The session id and the dictation of a `201` answer.
fn session_of(answer: &Value) -> (String, DictationId) {
    let session = answer["session"].as_str().unwrap().to_owned();
    let dictation = answer["welcome"]["dictationId"].as_str().unwrap();
    (session, DictationId::parse(dictation).unwrap())
}

/// Lets the dictation's wait for a client run out, then waits until the ticker has ended it.
fn expires(fixture: &Fixture, within: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < within {
        fixture
            .clock
            .advance(DurationMs((RESUME_SECONDS + 1) * 1000));
        if fixture.hub.dictations() == 0 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

// covers: REQ-SERVE-033
#[test]
fn a_client_that_drops_its_stream_does_not_keep_its_dictation() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let server = serve(&runtime, &fixture, quick_idle());
    let address = server.address;
    let (status, answer) = runtime.block_on(open(address, "speaker", &open_speaker()));
    assert_eq!(status, 201);
    let (session, _dictation) = session_of(&answer);
    runtime.block_on(async {
        let path = format!("/v1/sessions/{session}/events");
        let host = address.to_string();
        let head = raw::head("GET", &path, &host, Some("speaker"), 0);
        let mut stream = raw::send(address, &head, b"").await;
        let (status, _rest) = raw::read_head(&mut stream).await;
        assert_eq!(status, 200);
        // The client goes in the middle of its stream.
        drop(stream);
    });
    assert!(
        expires(&fixture, Duration::from_secs(8)),
        "the dictation of a client that went expires and frees its room"
    );
    assert_eq!(fixture.hub.kept_sound_reserved_ms(), 0);
}

// covers: REQ-SERVE-033
#[test]
fn a_client_that_stops_polling_does_not_keep_its_dictation() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let server = serve(&runtime, &fixture, quick_idle());
    let address = server.address;
    let (status, answer) = runtime.block_on(open(address, "speaker", &open_speaker()));
    assert_eq!(status, 201);
    let (session, _dictation) = session_of(&answer);
    let path = format!("/v1/sessions/{session}/events?after=0&wait=0");
    let (status, _body) = runtime.block_on(request(address, "GET", &path, Vec::new()));
    assert_eq!(status, 200);
    // A poll that waits, and a client that goes in the middle of it.
    runtime.block_on(async {
        let path = format!("/v1/sessions/{session}/events?wait=2");
        let host = address.to_string();
        let head = raw::head("GET", &path, &host, Some("speaker"), 0);
        let stream = raw::send(address, &head, b"").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(stream);
    });
    assert!(
        expires(&fixture, Duration::from_secs(8)),
        "the dictation of a client that stopped polling expires and frees its room"
    );
    let (status, _body) = runtime.block_on(request(address, "GET", &path, Vec::new()));
    assert_eq!(status, 404, "the session is gone");
}

// covers: REQ-SERVE-034
#[test]
fn a_resume_keeps_the_person_a_service_acts_for() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("service", Role::Speaker);
    fixture.access.allow_delegation("service");
    let server = serve(&runtime, &fixture, TransportLimits::default());
    let address = server.address;
    let hello = json!({
        "kind": "open", "profile": PROFILE, "role": "speaker", "onBehalfOf": "person-a"
    });
    let (status, answer) = runtime.block_on(open(address, "service", &hello));
    assert_eq!(status, 201);
    let (session, dictation) = session_of(&answer);
    let _stream = runtime.block_on(async {
        let target = Target {
            address,
            version: Version::One,
            tls: false,
        };
        let mut http = Http::new(target).await;
        let path = format!("/v1/sessions/{session}/events");
        let response = http
            .send("GET", &path, "service", Vec::new(), Some(1))
            .await;
        assert_eq!(response.status(), 200, "resumed");
        response
    });
    fixture.hub.revoke("person-a", &dictation);
    let command = command_json(&ClientMessage {
        ask: 1,
        command: focus_on_notes(),
    });
    let path = format!("/v1/sessions/{session}/commands");
    let body = command.to_string().into_bytes();
    let (status, body) = runtime.block_on(request_as(address, "service", ("POST", &path), body));
    assert_eq!(status, 410, "{body}");
    assert!(body.contains("revoked"), "{body}");
}

// covers: REQ-SERVE-035
#[test]
fn a_refused_resume_ends_the_http_session() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let limits = TransportLimits {
        http_sessions_max: 1,
        ..TransportLimits::default()
    };
    let server = serve(&runtime, &fixture, limits);
    let address = server.address;
    let (status, answer) = runtime.block_on(open(address, "speaker", &open_speaker()));
    assert_eq!(status, 201);
    let (session, _dictation) = session_of(&answer);
    fixture.access.withdraw("speaker");
    let status = runtime.block_on(async {
        let target = Target {
            address,
            version: Version::One,
            tls: false,
        };
        let mut http = Http::new(target).await;
        let path = format!("/v1/sessions/{session}/events");
        let response = http
            .send("GET", &path, "speaker", Vec::new(), Some(1))
            .await;
        response.status().as_u16()
    });
    assert_eq!(status, 403, "the resume is refused");
    let path = format!("/v1/sessions/{session}/events?after=0");
    let (status, _body) = runtime.block_on(request(address, "GET", &path, Vec::new()));
    assert_eq!(status, 404, "the session is gone");
    fixture.access.allow("speaker", Role::Speaker);
    let (status, answer) = runtime.block_on(open(address, "speaker", &open_speaker()));
    assert_eq!(status, 201, "its place is free: {answer}");
}

// covers: REQ-SERVE-036
#[test]
fn a_session_has_one_stream_at_a_time() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let server = serve(&runtime, &fixture, TransportLimits::default());
    let address = server.address;
    let (status, answer) = runtime.block_on(open(address, "speaker", &open_speaker()));
    assert_eq!(status, 201);
    let (session, _dictation) = session_of(&answer);
    let open_streams = runtime.block_on(async {
        let path = format!("/v1/sessions/{session}/events");
        let host = address.to_string();
        let head = raw::head("GET", &path, &host, Some("speaker"), 0);
        let mut streams = Vec::new();
        for _ in 0..8 {
            streams.push(raw::send(address, &head, b""));
        }
        let mut streams = futures_util::future::join_all(streams).await;
        let mut heads = Vec::new();
        for stream in &mut streams {
            heads.push(raw::read_head(stream).await.1);
        }
        let mut open = 0;
        for (stream, rest) in streams.iter_mut().zip(heads) {
            let (seen, ended) = raw::read_for(stream, Duration::from_millis(500)).await;
            if !ended && !(rest + &seen).contains("0\r\n\r\n") {
                open += 1;
            }
        }
        open
    });
    assert_eq!(open_streams, 1, "the last stream replaced every other");
}

// covers: REQ-SERVE-037
#[test]
fn a_snapshot_carries_its_number_as_the_streams_id() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture.access.allow("viewer", Role::Viewer);
    let speaker = fixture
        .hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    for part in 0..30 {
        say(&speaker, part).unwrap();
        let _read = speaker.pull_all();
    }
    let server = serve(&runtime, &fixture, TransportLimits::default());
    let address = server.address;
    let hello = json!({
        "kind": "attach", "dictationId": speaker.dictation().as_str(), "role": "viewer",
        "receivedSeq": 0
    });
    let (status, answer) = runtime.block_on(open(address, "viewer", &hello));
    assert_eq!(status, 201, "{answer}");
    let session = answer["session"].as_str().unwrap().to_owned();
    let latest = answer["welcome"]["latestSeq"].as_u64().unwrap();
    let seen = runtime.block_on(async {
        let path = format!("/v1/sessions/{session}/events");
        let host = address.to_string();
        let head = raw::head("GET", &path, &host, Some("viewer"), 0);
        let mut stream = raw::send(address, &head, b"").await;
        let (_status, rest) = raw::read_head(&mut stream).await;
        let (more, _ended) = raw::read_for(&mut stream, Duration::from_millis(500)).await;
        rest + &more
    });
    assert!(seen.contains("\"snapshot\""), "{seen}");
    assert!(seen.contains(&format!("id: {latest}")), "{seen}");
}
