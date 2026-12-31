//! The Scribe Realtime streamer against a fake service: the query and key, the audio chunks,
//! partial and committed transcripts, the final commit, the service's errors and bad settings.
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

use std::net::TcpStream;

use fake_socket::{Shared, drain, eventually, next, say, serve};
use serde_json::Value;
use shruti_core::{DurationMs, SampleRate};
use shruti_hear::{HearFailure, Secret};
use shruti_setu::providers::scribe_realtime::{ScribeRealtime, ScribeRealtimeSettings};
use shruti_setu::{LiveText, StreamSetupError, Streamer};
use tungstenite::{Message, WebSocket};

const RATE: SampleRate = SampleRate(16_000);
const SOUND: [i16; 1_600] = [100; 1_600];

fn settings(address: &str) -> ScribeRealtimeSettings {
    let key = Secret::new("test-key".to_owned()).unwrap();
    ScribeRealtimeSettings::new(key)
        .with_address(address)
        .unwrap()
}

fn scribe(address: &str) -> ScribeRealtime {
    ScribeRealtime::new(settings(address)).unwrap()
}

fn chunk_of(message: &Message) -> Option<Value> {
    let Message::Text(text) = message else {
        return None;
    };
    serde_json::from_str(text.as_str()).ok()
}

/// Answers the first sound with a partial then a committed transcript and a new partial; the
/// final commit with the last committed transcript.
fn transcribing(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    say(
        socket,
        r#"{"message_type":"session_started","session_id":"s1"}"#,
    );
    let mut answered = false;
    while let Some(message) = next(socket, seen) {
        let Some(chunk) = chunk_of(&message) else {
            continue;
        };
        if chunk["commit"] == true {
            say(
                socket,
                r#"{"message_type":"committed_transcript","text":"again"}"#,
            );
            drain(socket, seen);
            return;
        }
        if !answered {
            answered = true;
            say(
                socket,
                r#"{"message_type":"partial_transcript","text":"hello wor"}"#,
            );
            say(
                socket,
                r#"{"message_type":"committed_transcript","text":"hello world"}"#,
            );
            say(
                socket,
                r#"{"message_type":"partial_transcript","text":"aga"}"#,
            );
        }
    }
}

// covers: REQ-SETU-036
#[test]
fn the_query_forces_the_language_and_format_and_carries_the_key_terms_within_limits() {
    let (address, seen) = serve(1, transcribing);
    let mut words: Vec<String> = (0..60).map(|n| format!("term{n}")).collect();
    words.insert(0, "a term far longer than twenty characters".to_owned());
    let mut stream = scribe(&address).open("bn-BD", RATE, &words).unwrap();
    stream.push(&SOUND).unwrap();
    assert!(eventually(2_000, || seen.lock().unwrap().connections == 1));
    let seen = seen.lock().unwrap();
    let pairs: Vec<&str> = seen.query.split('&').collect();
    assert!(pairs.contains(&"model_id=scribe_v2_realtime"));
    assert!(pairs.contains(&"language_code=bn"));
    assert!(pairs.contains(&"audio_format=pcm_16000"));
    assert!(pairs.contains(&"commit_strategy=vad"));
    assert!(pairs.contains(&"keyterms=term0"));
    assert!(!seen.query.contains("longer"));
    assert_eq!(
        pairs.iter().filter(|p| p.starts_with("keyterms=")).count(),
        50
    );
    assert_eq!(seen.header("xi-api-key").unwrap(), "test-key");
    assert!(!seen.query.contains("test-key"));
}

// covers: REQ-SETU-037
#[test]
fn sound_goes_as_base64_chunks_and_the_final_commit_gives_the_last_committed_words() {
    let (address, seen) = serve(1, transcribing);
    let mut stream = scribe(&address).open("en", RATE, &[]).unwrap();
    stream.push(&SOUND).unwrap();
    let mut text = LiveText::default();
    let moving_seen = eventually(3_000, || {
        text.take(&stream.poll());
        text.moving() == " aga"
    });
    assert!(moving_seen);
    assert_eq!(text.settled(), "hello world");
    let last = stream.finish(DurationMs(2_000)).unwrap();
    text.take(&last);
    assert_eq!((text.settled(), text.moving()), ("hello world again", ""));
    let seen = seen.lock().unwrap();
    let first: Value = serde_json::from_str(&seen.texts[0]).unwrap();
    assert_eq!(first["message_type"], "input_audio_chunk");
    assert_eq!(first["sample_rate"], 16_000);
    assert_eq!(first["commit"], false);
    let audio = data_encoding::BASE64
        .decode(first["audio_base_64"].as_str().unwrap().as_bytes())
        .unwrap();
    assert_eq!(audio.len(), SOUND.len() * 2);
    assert_eq!(&audio[..2], &100_i16.to_le_bytes());
}

fn refusing_the_key(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    say(socket, r#"{"message_type":"auth_error","error":"no"}"#);
    drain(socket, seen);
}

// covers: REQ-SETU-038
#[test]
fn an_error_of_the_service_fails_the_stream_and_a_language_or_rate_it_lacks_is_refused() {
    let (address, _seen) = serve(1, refusing_the_key);
    let mut stream = scribe(&address).open("en", RATE, &[]).unwrap();
    assert!(eventually(3_000, || stream.failure().is_some()));
    let refused = HearFailure::Auth { status: None };
    assert_eq!(stream.failure(), Some(refused));
    assert_eq!(stream.push(&SOUND), Err(refused));
    let mut streamer = scribe(&address);
    assert_eq!(
        streamer.open("english", RATE, &[]).err(),
        Some(HearFailure::Refused)
    );
    assert_eq!(
        streamer.open("en", SampleRate(11_025), &[]).err(),
        Some(HearFailure::Refused)
    );
}

// covers: REQ-SETU-039
#[test]
fn plain_sockets_go_only_to_this_computer_and_the_key_is_never_shown() {
    let key = Secret::new("test-key".to_owned()).unwrap();
    let plain = ScribeRealtimeSettings::new(key.clone()).with_address("ws://speech.example/x");
    assert_eq!(plain.err(), Some(StreamSetupError::PlainSocket));
    let odd = ScribeRealtimeSettings::new(key.clone()).with_address("https://speech.example");
    assert_eq!(odd.err(), Some(StreamSetupError::BadAddress));
    let settings = ScribeRealtimeSettings::new(key);
    assert!(!format!("{settings:?}").contains("test-key"));
    let streamer = ScribeRealtime::new(settings).unwrap();
    assert!(!format!("{streamer:?}").contains("test-key"));
    assert_eq!(streamer.name(), "scribe-realtime");
}
