//! Why a provider failed, told apart for every provider of Setu: a key refused (401, 403) is
//! `Auth` with its status, a quota used up (402, 429) is `Quota` with the provider's
//! `Retry-After`, another 4xx is `Rejected`, a 5xx or a connection refused is `Unavailable`, and
//! a TLS handshake that fails is `Tls`. The batch providers against a fake HTTP server; the
//! streamers against a fake service that refuses the handshake or says why in a message.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::wildcard_enum_match_arm,
    clippy::let_underscore_must_use,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

mod fake_socket;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use fake_socket::{Shared, drain, eventually, say, serve};
use shruti_core::{DurationMs, SampleRate};
use shruti_hear::{HearFailure, Recognise, Request, Secret};
use shruti_setu::providers::openrouter::Mode;
use shruti_setu::providers::scribe_realtime::{ScribeRealtime, ScribeRealtimeSettings};
use shruti_setu::providers::soniox::{Soniox, SonioxSettings};
use shruti_setu::providers::{
    DeepgramProvider, DeepgramSettings, OpenRouterProvider, OpenRouterSettings, ScribeProvider,
    ScribeSettings,
};
use shruti_setu::{LiveStream, Streamer};
use tungstenite::WebSocket;

static SOUND: [i16; 16_000] = [300; 16_000];
const RATE: SampleRate = SampleRate(16_000);

fn key() -> Secret {
    Secret::new("test-key-never-shown".to_owned()).unwrap()
}

/// The statuses tried, the `Retry-After` sent with each, and the failure each must be.
fn statuses() -> Vec<(u16, Option<&'static str>, HearFailure)> {
    vec![
        (401, None, HearFailure::Auth { status: Some(401) }),
        (403, None, HearFailure::Auth { status: Some(403) }),
        (
            402,
            None,
            HearFailure::Quota {
                status: Some(402),
                retry_after_s: None,
            },
        ),
        (
            429,
            Some("17"),
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: Some(17),
            },
        ),
        (400, None, HearFailure::Rejected { status: 400 }),
        (500, None, HearFailure::Unavailable),
    ]
}

/// A server on this computer answering every request (read whole) with `status`, its
/// `Retry-After` if any, and a JSON error body; its address, `http://` or `ws://` by `scheme`.
fn failing(scheme: &str, status: u16, retry_after: Option<&'static str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("{scheme}://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ignored = answer(stream, status, retry_after);
        }
    });
    address
}

fn answer(stream: TcpStream, status: u16, retry_after: Option<&str>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let mut length = 0_usize;
    let mut continues = false;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim_end().to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        continues |= line == "expect: 100-continue";
    }
    if continues {
        writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let wait = retry_after.map_or_else(String::new, |s| format!("Retry-After: {s}\r\n"));
    let reply = r#"{"error":{"message":"no"}}"#;
    let head = format!(
        "HTTP/1.1 {status} No\r\nContent-Type: application/json\r\n{wait}Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        reply.len()
    );
    writer.write_all(head.as_bytes())?;
    writer.write_all(reply.as_bytes())?;
    writer.flush()
}

/// An address on this computer where nothing listens.
fn nobody(scheme: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("{scheme}://{}", listener.local_addr().unwrap());
    drop(listener);
    address
}

/// An address on this computer (`https://` or `wss://` by `scheme`) whose server does not
/// speak TLS: it answers the handshake with plain HTTP, so the handshake fails.
fn not_tls(scheme: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("{scheme}://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut hello = [0_u8; 512];
            let _read = stream.read(&mut hello);
            let _written =
                stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        }
    });
    address
}

fn hear(provider: &mut dyn Recognise) -> Result<(), HearFailure> {
    let request = Request::new(&SOUND, RATE, "en", DurationMs(5_000));
    provider.hear(&request).map(|_heard| ())
}

/// Tries a batch provider made by `make` (given the server's base address) with every status,
/// a connection refused and a failed TLS handshake.
fn every_failure_of(make: &dyn Fn(&str) -> Box<dyn Recognise>) {
    for (status, retry_after, wanted) in statuses() {
        let address = failing("http", status, retry_after);
        assert_eq!(hear(&mut *make(&address)), Err(wanted), "{status}");
    }
    let refused = hear(&mut *make(&nobody("http")));
    assert_eq!(refused, Err(HearFailure::Unavailable));
    let handshake = hear(&mut *make(&not_tls("https")));
    assert_eq!(handshake, Err(HearFailure::Tls));
}

// covers: REQ-FAIL-003
#[test]
fn scribe_names_every_failure() {
    every_failure_of(&|address| {
        let settings = ScribeSettings::new(key()).with_address(address).unwrap();
        Box::new(ScribeProvider::new(settings))
    });
}

// covers: REQ-FAIL-003
#[test]
fn deepgram_names_every_failure() {
    every_failure_of(&|address| {
        let settings = DeepgramSettings::new(key()).with_address(address).unwrap();
        Box::new(DeepgramProvider::new(settings))
    });
}

// covers: REQ-FAIL-003
#[test]
fn openrouter_names_every_failure_in_both_modes() {
    for mode in [Mode::Chat, Mode::Transcription] {
        every_failure_of(&|address| {
            let settings = OpenRouterSettings::new("router", "some/model", mode, key())
                .unwrap()
                .with_address(address)
                .unwrap();
            Box::new(OpenRouterProvider::new(settings))
        });
    }
}

/// The failure a stream opened by `streamer` comes to.
fn stream_failure(streamer: &mut dyn Streamer) -> Option<HearFailure> {
    let mut stream: Box<dyn LiveStream> = streamer.open("en", RATE, &[]).unwrap();
    assert!(eventually(5_000, || stream.failure().is_some()));
    stream.failure()
}

fn scribe_realtime(address: &str) -> ScribeRealtime {
    let settings = ScribeRealtimeSettings::new(key())
        .with_address(address)
        .unwrap();
    ScribeRealtime::new(settings).unwrap()
}

fn soniox(address: &str) -> Soniox {
    Soniox::new(SonioxSettings::new(key()).with_address(address).unwrap()).unwrap()
}

/// Tries a streamer made by `make` (given the service's address) with every status of the
/// handshake, a connection refused and a failed TLS handshake.
fn every_handshake_failure_of(make: &dyn Fn(&str) -> Box<dyn Streamer>) {
    for (status, retry_after, wanted) in statuses() {
        let address = format!("{}/listen", failing("ws", status, retry_after));
        assert_eq!(
            stream_failure(&mut *make(&address)),
            Some(wanted),
            "{status}"
        );
    }
    let refused = stream_failure(&mut *make(&format!("{}/listen", nobody("ws"))));
    assert_eq!(refused, Some(HearFailure::Unavailable));
    let handshake = stream_failure(&mut *make(&format!("{}/listen", not_tls("wss"))));
    assert_eq!(handshake, Some(HearFailure::Tls));
}

fn quota_message(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    say(socket, r#"{"message_type":"quota_exceeded","error":"no"}"#);
    drain(socket, seen);
}

fn key_refused_message(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    say(socket, r#"{"error_code":401,"error_message":"no"}"#);
    drain(socket, seen);
}

// covers: REQ-FAIL-003
#[test]
fn scribe_realtime_names_every_failure() {
    every_handshake_failure_of(&|address| Box::new(scribe_realtime(address)));
    let (address, _seen) = serve(1, quota_message);
    let quota = HearFailure::Quota {
        status: None,
        retry_after_s: None,
    };
    assert_eq!(stream_failure(&mut scribe_realtime(&address)), Some(quota));
}

// covers: REQ-FAIL-003
#[test]
fn soniox_names_every_failure() {
    every_handshake_failure_of(&|address| Box::new(soniox(address)));
    let (address, _seen) = serve(1, key_refused_message);
    let auth = HearFailure::Auth { status: Some(401) };
    assert_eq!(stream_failure(&mut soniox(&address)), Some(auth));
}
