//! Streaming for the live pass: the Soniox streamer against a fake service, pushes that never
//! wait, finishing within the budget, and the live feed opening again after a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::wildcard_enum_match_arm,
    clippy::let_underscore_must_use,
    clippy::cognitive_complexity,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

mod fake_socket;

use std::net::TcpStream;
use std::time::{Duration, Instant};

use fake_socket::{Shared, drain, eventually, next, say, serve, serve_stalled};
use serde_json::Value;
use shruti_core::{DurationMs, SampleRate};
use shruti_hear::{HearFailure, Secret};
use shruti_setu::providers::soniox::{Soniox, SonioxSettings};
use shruti_setu::{FeedSettings, LiveFeed, LiveStream, LiveText, LiveWords, Streamer};
use tungstenite::{Message, WebSocket};

const RATE: SampleRate = SampleRate(16_000);
const SOUND: [i16; 1_600] = [100; 1_600];

fn soniox(address: &str) -> Soniox {
    let key = Secret::new("test-key".to_owned()).unwrap();
    Soniox::new(SonioxSettings::new(key).with_address(address).unwrap()).unwrap()
}

fn terms() -> Vec<String> {
    vec!["harbour".to_owned(), "lantern".to_owned()]
}

/// Answers sound with a provisional word, then a final one and a new tail; the end of the sound
/// with the last final word and `finished`.
fn speaking(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    let mut answered = false;
    while let Some(message) = next(socket, seen) {
        match message {
            Message::Binary(_) if !answered => {
                answered = true;
                say(socket, r#"{"tokens":[{"text":"hel","is_final":false}]}"#);
                std::thread::sleep(Duration::from_millis(50));
                say(
                    socket,
                    r#"{"tokens":[{"text":"hello","is_final":true,"start_ms":0,"end_ms":400},
                    {"text":" wor","is_final":false}]}"#,
                );
            }
            Message::Text(text) if text.as_str().is_empty() => {
                say(
                    socket,
                    r#"{"tokens":[{"text":" world","is_final":true,"start_ms":400,"end_ms":800}]}"#,
                );
                say(socket, r#"{"tokens":[],"finished":true}"#);
                return;
            }
            _ => {}
        }
    }
}

fn poll_until(stream: &mut dyn LiveStream, ms: u64, text: &mut LiveText) -> Vec<LiveWords> {
    let mut all = Vec::new();
    eventually(ms, || {
        let words = stream.poll();
        text.take(&words);
        all.extend(words);
        text.settled() == "hello"
    });
    all
}

// covers: REQ-SETU-030
#[test]
fn the_configuration_forces_the_language_and_sends_the_terms_with_the_key_in_a_header() {
    let (address, seen) = serve(1, speaking);
    let mut stream = soniox(&address).open("en-GB", RATE, &terms()).unwrap();
    stream.push(&SOUND).unwrap();
    assert!(eventually(2_000, || !seen.lock().unwrap().texts.is_empty()));
    let seen = seen.lock().unwrap();
    let config: Value = serde_json::from_str(&seen.texts[0]).unwrap();
    assert_eq!(config["model"], "stt-rt-v6");
    assert_eq!(config["audio_format"], "pcm_s16le");
    assert_eq!(config["sample_rate"], 16_000);
    assert_eq!(config["num_channels"], 1);
    assert_eq!(config["language_hints"], serde_json::json!(["en"]));
    assert_eq!(config["language_hints_strict"], true);
    assert_eq!(
        config["context"]["terms"],
        serde_json::json!(["harbour", "lantern"])
    );
    assert!(config.get("api_key").is_none());
    assert_eq!(seen.header("authorization").unwrap(), "Bearer test-key");
}

// covers: REQ-SETU-031
#[test]
fn sound_goes_as_binary_frames_and_provisional_words_come_before_final_ones() {
    let (address, seen) = serve(1, speaking);
    let mut stream = soniox(&address).open("en", RATE, &[]).unwrap();
    stream.push(&SOUND).unwrap();
    let mut text = LiveText::default();
    let words = poll_until(stream.as_mut(), 3_000, &mut text);
    assert!(seen.lock().unwrap().audio_bytes >= SOUND.len() * 2);
    let first_moving = words.iter().position(|w| w.provisional && w.text == "hel");
    let first_settled = words.iter().position(|w| !w.provisional).unwrap();
    assert!(first_moving.unwrap() < first_settled);
    assert_eq!(words[first_settled].text, "hello");
    assert_eq!(words[first_settled].start_ms, Some(0));
    assert_eq!(words[first_settled].end_ms, Some(400));
    assert_eq!((text.settled(), text.moving()), ("hello", " wor"));
}

// covers: REQ-SETU-032
#[test]
fn finishing_ends_the_sound_and_gives_the_last_final_words_within_the_budget() {
    let (address, seen) = serve(1, speaking);
    let mut stream = soniox(&address).open("en", RATE, &[]).unwrap();
    stream.push(&SOUND).unwrap();
    let mut text = LiveText::default();
    poll_until(stream.as_mut(), 3_000, &mut text);
    let started = Instant::now();
    let last = stream.finish(DurationMs(2_000)).unwrap();
    assert!(started.elapsed() < Duration::from_millis(2_000));
    text.take(&last);
    assert_eq!(text.settled(), "hello world");
    assert!(seen.lock().unwrap().texts.iter().any(String::is_empty));
}

fn silent(socket: &mut WebSocket<TcpStream>, seen: &Shared, _number: usize) {
    drain(socket, seen);
}

// covers: REQ-SETU-033
#[test]
fn finishing_a_service_that_never_finishes_times_out_within_the_budget() {
    let (address, _seen) = serve(1, silent);
    let mut stream = soniox(&address).open("en", RATE, &[]).unwrap();
    stream.push(&SOUND).unwrap();
    let started = Instant::now();
    assert_eq!(stream.finish(DurationMs(300)), Err(HearFailure::TimedOut));
    assert!(started.elapsed() < Duration::from_millis(800));
}

// covers: REQ-SETU-034
#[test]
fn a_push_never_waits_on_a_stalled_service_and_the_sound_dropped_is_counted() {
    let address = serve_stalled(1_500);
    let key = Secret::new("test-key".to_owned()).unwrap();
    let settings = SonioxSettings::new(key)
        .with_address(&address)
        .unwrap()
        .with_queue(4);
    let mut stream = Soniox::new(settings)
        .unwrap()
        .open("en", RATE, &[])
        .unwrap();
    for _ in 0..100 {
        let started = Instant::now();
        stream.push(&SOUND).unwrap();
        assert!(started.elapsed() < Duration::from_millis(20));
    }
    assert!(stream.dropped() > 0);
    assert!(stream.dropped() <= 100 * SOUND.len() as u64);
}

/// The first connection is dropped once configured; the second says one final word.
fn dropping_then_speaking(socket: &mut WebSocket<TcpStream>, seen: &Shared, number: usize) {
    next(socket, seen);
    if number == 0 {
        return;
    }
    say(socket, r#"{"tokens":[{"text":"again","is_final":true}]}"#);
    drain(socket, seen);
}

// covers: REQ-SETU-035
#[test]
fn the_live_feed_opens_again_after_the_service_drops_it_and_clears_the_lost_tail() {
    let (address, seen) = serve(2, dropping_then_speaking);
    let mut feed = LiveFeed::new(Box::new(soniox(&address)), "en", RATE, &terms())
        .with_settings(FeedSettings::backing_off(20, 100));
    let mut text = LiveText::default();
    let mut cleared = false;
    let heard = eventually(5_000, || {
        feed.push(&SOUND);
        let words = feed.poll();
        let empty_tail = words.iter().any(|w| w.provisional && w.text.is_empty());
        cleared |= empty_tail && words.iter().all(|w| w.provisional);
        text.take(&words);
        text.settled() == "again"
    });
    assert!(heard);
    assert!(cleared);
    let stats = feed.stats();
    assert!(stats.reopened() >= 1);
    assert!(stats.failures >= 1);
    assert!(stats.open);
    assert_eq!(seen.lock().unwrap().connections, 2);
}
