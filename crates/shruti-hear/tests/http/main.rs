//! The HTTP recogniser against a fake server on this computer: what it sends, what it makes of
//! each answer, and that it keeps the recogniser contract.
#![cfg(all(feature = "http", feature = "contract"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

mod server;

use std::time::{Duration, Instant};

use server::{Reply, Seen, Server, failing, failure_statuses, nobody, not_tls};
use shruti_core::{DurationMs, SampleRate, WordTime};
use shruti_hear::contract::{ContractInput, DEADLINE_SLACK_MS, check};
use shruti_hear::{
    HearFailure, HttpRecogniser, HttpSettings, Recognise, Request, Secret, SystemClock,
};

const KEY: &str = "sk-test-key-never-shown";
const TIMED: &str = r#"{"text":" No water seen.","words":[
    {"word":"No","start":0.0,"end":0.25},
    {"word":"water","start":0.25,"end":0.6},
    {"word":"seen.","start":0.6,"end":0.98}]}"#;

fn recogniser(address: &str) -> HttpRecogniser {
    let settings = HttpSettings::new(address, "small")
        .unwrap()
        .with_key(Secret::new(KEY.to_owned()).unwrap())
        .with_word_times(true);
    HttpRecogniser::new(settings).unwrap()
}

fn json(status: u16, body: &str) -> Reply {
    Reply::Json(status, body.to_owned())
}

fn hear(recogniser: &mut HttpRecogniser, budget_ms: u64) -> Result<String, HearFailure> {
    let words = vec!["valve".to_owned(), "water".to_owned()];
    let sound = vec![300_i16; 16_000];
    let mut request = Request::new(&sound, SampleRate(16_000), "en-GB", DurationMs(budget_ms));
    request.words = &words;
    recogniser
        .hear(&request)
        .map(|heard| heard.text.as_str().to_owned())
}

fn keyed(recogniser: &mut HttpRecogniser, key: u64) -> Result<Vec<WordTime>, HearFailure> {
    let sound = vec![300_i16; 16_000];
    let request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(5_000));
    recogniser
        .hear_keyed(&request, key)
        .map(|timed| timed.times)
}

// covers: REQ-HTTP-001
#[test]
fn the_request_carries_every_field() {
    let server = Server::start(|_| json(200, TIMED));
    let mut recogniser = recogniser(&server.address);
    assert_eq!(
        hear(&mut recogniser, 5_000).as_deref(),
        Ok("No water seen.")
    );
    let seen: Seen = server.seen().remove(0);
    assert_eq!(seen.line.trim(), "POST /v1/audio/transcriptions HTTP/1.1");
    let fields = [
        ("model", "small"),
        ("language", "en"),
        ("prompt", "valve, water"),
        ("response_format", "verbose_json"),
        ("timestamp_granularities[]", "word"),
    ];
    for (name, value) in fields {
        assert_eq!(seen.field(name).as_deref(), Some(value), "{name}");
    }
    let bearer = format!("Bearer {KEY}");
    assert_eq!(seen.header("authorization"), Some(bearer.as_str()));
}

// covers: REQ-HTTP-001
#[test]
fn the_clip_is_sent_as_a_wav_file_at_its_rate() {
    let server = Server::start(|_| json(200, TIMED));
    hear(&mut recogniser(&server.address), 5_000).unwrap();
    let file = server.seen().remove(0).file().unwrap();
    assert_eq!(&file[..4], b"RIFF");
    assert_eq!(&file[24..28], &16_000_u32.to_le_bytes());
    assert_eq!(&file[34..36], &16_u16.to_le_bytes());
    assert_eq!(file.len(), 44 + 32_000);
    assert_eq!(&file[44..46], &300_i16.to_le_bytes());
}

fn formats(server: &Server) -> Vec<String> {
    server
        .seen()
        .iter()
        .map(|seen| seen.field("response_format").unwrap())
        .collect()
}

// covers: REQ-HTTP-001
#[test]
fn a_server_that_refuses_verbose_answers_is_asked_for_json_from_then_on() {
    let server = Server::start(|seen| match seen.field("response_format").as_deref() {
        Some("verbose_json") => json(
            400,
            r#"{"error":{"message":"response_format 'verbose_json' is not supported"}}"#,
        ),
        _ => json(200, r#"{"text":"no water seen"}"#),
    });
    let mut recogniser = recogniser(&server.address);
    assert_eq!(hear(&mut recogniser, 5_000).as_deref(), Ok("no water seen"));
    assert_eq!(hear(&mut recogniser, 5_000).as_deref(), Ok("no water seen"));
    assert_eq!(formats(&server), ["verbose_json", "json", "json"]);
}

// covers: REQ-HTTP-008
#[test]
fn a_refusal_that_does_not_name_the_format_is_not_sent_again() {
    let refusals = [
        (400, r#"{"error":"unsupported language"}"#),
        (422, r#"{"error":"bad model"}"#),
        (415, r#"{"error":"bad file"}"#),
    ];
    for (status, body) in refusals {
        let server = Server::start(move |_| json(status, body));
        let mut recogniser = recogniser(&server.address);
        let rejected = Err(HearFailure::Rejected { status });
        assert_eq!(hear(&mut recogniser, 5_000), rejected);
        assert_eq!(hear(&mut recogniser, 5_000), rejected);
        assert_eq!(
            formats(&server),
            ["verbose_json", "verbose_json"],
            "{status}"
        );
    }
}

// covers: REQ-HTTP-008
#[test]
fn a_clip_too_large_is_refused_and_never_uploaded_again() {
    let server = Server::start(|_| {
        json(
            413,
            r#"{"error":"payload too large for response_format verbose_json"}"#,
        )
    });
    let mut recogniser = recogniser(&server.address);
    let rejected = Err(HearFailure::Rejected { status: 413 });
    assert_eq!(hear(&mut recogniser, 5_000), rejected);
    assert_eq!(formats(&server), ["verbose_json"]);
}

// covers: REQ-HTTP-008
#[test]
fn a_format_named_refusal_by_a_server_down_is_not_a_reason_to_send_again() {
    let server = Server::start(|_| json(503, r#"{"error":"response_format busy"}"#));
    let mut recogniser = recogniser(&server.address);
    assert_eq!(hear(&mut recogniser, 5_000), Err(HearFailure::Unavailable));
    assert_eq!(formats(&server), ["verbose_json"]);
}

// covers: REQ-HTTP-004
#[test]
fn word_times_become_milliseconds_when_the_server_gives_them() {
    let server = Server::start(|_| json(200, TIMED));
    let times = keyed(&mut recogniser(&server.address), 7).unwrap();
    let expected =
        [(0, 250), (250, 600), (600, 980)].map(|(start_ms, end_ms)| WordTime { start_ms, end_ms });
    assert_eq!(times, expected);
    let plain = Server::start(|_| json(200, r#"{"text":"no water seen"}"#));
    assert_eq!(keyed(&mut recogniser(&plain.address), 7), Ok(Vec::new()));
}

// covers: REQ-HTTP-005
#[test]
fn the_request_key_is_sent_with_the_dictation_id() {
    let server = Server::start(|_| json(200, TIMED));
    let mut recogniser = recogniser(&server.address);
    keyed(&mut recogniser, 0xab).unwrap();
    recogniser.set_dictation_id(Some("dictation-7")).unwrap();
    keyed(&mut recogniser, 0xab).unwrap();
    hear(&mut recogniser, 5_000).unwrap();
    let keys: Vec<Option<String>> = server
        .seen()
        .iter()
        .map(|seen| seen.header("idempotency-key").map(str::to_owned))
        .collect();
    let joined = Some("dictation-7-00000000000000ab".to_owned());
    assert_eq!(keys, [None, joined, None]);
    assert!(recogniser.set_dictation_id(Some("bad\nid")).is_err());
}

// covers: REQ-HTTP-003
#[test]
fn refusals_and_absences_are_told_apart() {
    let cases = [
        (422, HearFailure::Rejected { status: 422 }),
        (413, HearFailure::Rejected { status: 413 }),
        (401, HearFailure::Auth { status: Some(401) }),
        (
            429,
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: None,
            },
        ),
        (500, HearFailure::Unavailable),
        (503, HearFailure::Unavailable),
    ];
    for (status, failure) in cases {
        let server = Server::start(move |_| json(status, r#"{"error":"no"}"#));
        assert_eq!(hear(&mut recogniser(&server.address), 5_000), Err(failure));
    }
    assert_eq!(
        hear(&mut recogniser(&nobody()), 5_000),
        Err(HearFailure::Unavailable)
    );
    let hangs_up = Server::start(|_| Reply::Hang);
    assert!(hear(&mut recogniser(&hangs_up.address), 5_000).is_err());
}

// covers: REQ-HTTP-003
#[test]
fn an_empty_clip_is_refused_before_anything_is_sent() {
    let server = Server::start(|_| json(200, TIMED));
    let request = Request::new(&[], SampleRate(16_000), "en", DurationMs(5_000));
    let answer = recogniser(&server.address).hear(&request);
    assert_eq!(answer, Err(HearFailure::EmptyClip));
    std::thread::sleep(Duration::from_millis(100));
    assert!(server.seen().is_empty());
}

// covers: REQ-HTTP-002
#[test]
fn a_slow_server_is_given_up_at_the_budget() {
    let slow = Reply::Slow(Duration::from_secs(5), 200, TIMED.to_owned());
    let reply = std::sync::Mutex::new(Some(slow));
    let server = Server::start(move |_| reply.lock().unwrap().take().unwrap_or(Reply::Hang));
    let mut recogniser = recogniser(&server.address);
    let started = Instant::now();
    assert_eq!(hear(&mut recogniser, 300), Err(HearFailure::TimedOut));
    let took = started.elapsed().as_millis();
    assert!(took < u128::from(300 + DEADLINE_SLACK_MS), "took {took} ms");
    assert_eq!(hear(&mut recogniser, 0), Err(HearFailure::TimedOut));
}

// covers: REQ-HTTP-003
#[test]
fn a_broken_or_endless_answer_is_broken() {
    for body in [
        "not json",
        r#"{"words":[]}"#,
        r#"{"text":7}"#,
        "{\"text\":\"a",
    ] {
        let server = Server::start(move |_| json(200, body));
        assert_eq!(
            hear(&mut recogniser(&server.address), 5_000),
            Err(HearFailure::Broken),
            "{body}"
        );
    }
    let huge = Server::start(|_| Reply::Huge(8 * 1_048_576));
    let started = Instant::now();
    assert_eq!(
        hear(&mut recogniser(&huge.address), 5_000),
        Err(HearFailure::Broken)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

// covers: REQ-HTTP-006
#[test]
fn no_key_word_or_sound_shows() {
    let server = Server::start(|_| json(500, r#"{"error":"valve"}"#));
    let mut recogniser = recogniser(&server.address);
    let failure = hear(&mut recogniser, 5_000).unwrap_err();
    let shown = format!("{recogniser:?} {failure} {failure:?}");
    assert!(!shown.contains(KEY));
    assert!(!shown.contains("valve"));
    assert!(shown.contains("redacted"));
}

// covers: REQ-HTTP-007
#[test]
fn the_recogniser_keeps_the_contract_against_the_fake_server() {
    let server = Server::start(|seen| match seen.field("language").as_deref() {
        Some("en") => json(200, TIMED),
        _ => json(400, r#"{"error":"unsupported language"}"#),
    });
    let mut recogniser = recogniser(&server.address);
    let clock = SystemClock::new();
    let input = ContractInput {
        expected: Some("no water seen".to_owned()),
        budget: DurationMs(5_000),
        ..ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en")
    };
    assert_eq!(check(&mut recogniser, &clock, &input), Ok(()));
}

// covers: REQ-FAIL-003
#[test]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
fn every_failure_is_named_with_its_reason_and_status() {
    for (status, retry_after, wanted) in failure_statuses() {
        let server = Server::start(move |_| failing(status, retry_after));
        let got = hear(&mut recogniser(&server.address), 5_000);
        assert_eq!(got, Err(wanted), "{status}");
        assert_eq!(server.seen().len(), 1, "{status}: sent once");
    }
    let refused = hear(&mut recogniser(&nobody()), 5_000);
    assert_eq!(refused, Err(HearFailure::Unavailable));
    let handshake = hear(&mut recogniser(&not_tls()), 5_000);
    assert_eq!(handshake, Err(HearFailure::Tls));
}
