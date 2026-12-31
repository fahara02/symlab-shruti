//! The OpenRouter provider against a fake server on this computer: what it sends, how it reads
//! answers and failures, and its budget.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::as_conversions,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use shruti_core::{DurationMs, SampleRate};
use shruti_hear::contract::DEADLINE_SLACK_MS;
use shruti_hear::{HearFailure, Recognise, Request, Secret, SystemClock};
use shruti_setu::providers::openrouter::{Mode, OpenRouterProvider, OpenRouterSettings};
use shruti_setu::{Provider, Router, RouterSettings};

const SOUND: [i16; 1600] = [100; 1600];

/// One canned answer: a status, a body, and a wait before answering.
#[derive(Clone)]
struct Canned {
    status: u16,
    body: String,
    wait_ms: u64,
}

fn canned(status: u16, body: &str) -> Canned {
    Canned {
        status,
        body: body.to_owned(),
        wait_ms: 0,
    }
}

fn chat_answer(content: &str) -> Canned {
    let body = serde_json::json!({"choices":[{"message":{"role":"assistant","content":content}}]});
    canned(200, &body.to_string())
}

/// One request the server took: its head (request line and headers) and its body.
struct Seen {
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
    fn header(&self, name: &str) -> Option<String> {
        let wanted = format!("{}:", name.to_ascii_lowercase());
        self.head
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with(&wanted))
            .map(|line| line[wanted.len()..].trim().to_owned())
    }
}

type Log = Arc<Mutex<Vec<Seen>>>;

/// A server that answers each connection with the next canned answer, then stops.
fn serve(answers: Vec<Canned>) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&log);
    thread::spawn(move || {
        for answer in answers {
            let (stream, _) = listener.accept().unwrap();
            answer_one(stream, &answer, &kept);
        }
    });
    (address, log)
}

fn answer_one(mut stream: TcpStream, answer: &Canned, log: &Log) {
    let seen = read_request(&mut stream);
    log.lock().unwrap().push(seen);
    thread::sleep(Duration::from_millis(answer.wait_ms));
    let response = format!(
        "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
        answer.status,
        answer.body.len(),
        answer.body
    );
    let _gone = stream.write_all(response.as_bytes());
}

fn read_request(stream: &mut TcpStream) -> Seen {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 8192];
    let head_end = loop {
        let read = stream.read(&mut chunk).unwrap();
        assert!(read > 0, "the request ended early");
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let length: usize = head
        .lines()
        .find_map(|line| {
            let lower = line.to_ascii_lowercase();
            lower
                .strip_prefix("content-length:")
                .map(|value| value.trim().parse().unwrap())
        })
        .unwrap_or(0);
    while bytes.len() < head_end + length {
        let read = stream.read(&mut chunk).unwrap();
        assert!(read > 0, "the body ended early");
        bytes.extend_from_slice(&chunk[..read]);
    }
    Seen {
        head,
        body: bytes[head_end..head_end + length].to_vec(),
    }
}

fn settings(name: &str, model: &str, mode: Mode, address: &str) -> OpenRouterSettings {
    let key = Secret::new("test-key".to_owned()).unwrap();
    OpenRouterSettings::new(name, model, mode, key)
        .unwrap()
        .with_address(address)
        .unwrap()
}

fn chat(address: &str) -> OpenRouterProvider {
    OpenRouterProvider::new(settings(
        "gemini-openrouter",
        "google/gemini-3-flash-preview",
        Mode::Chat,
        address,
    ))
}

fn hear(
    provider: &mut dyn Recognise,
    language: &str,
    words: &[String],
    budget: u64,
) -> Result<String, HearFailure> {
    let mut request = Request::new(&SOUND, SampleRate(16_000), language, DurationMs(budget));
    request.words = words;
    provider
        .hear(&request)
        .map(|heard| heard.text.as_str().to_owned())
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// The base64 WAV in an `input_audio` object, decoded.
fn decoded_audio(input_audio: &Value) -> Vec<u8> {
    assert_eq!(input_audio["format"], "wav");
    STANDARD
        .decode(input_audio["data"].as_str().unwrap())
        .unwrap()
}

// covers: REQ-SETU-040
#[test]
fn a_chat_request_carries_the_model_the_forced_language_the_clip_and_the_key() {
    let (address, log) = serve(vec![chat_answer("Open the valve.")]);
    let mut provider = chat(&address);
    assert_eq!(
        hear(&mut provider, "bn-BD", &[], 5_000).unwrap(),
        "Open the valve."
    );
    let seen = &log.lock().unwrap()[0];
    assert!(seen.head.starts_with("POST /api/v1/chat/completions "));
    assert_eq!(seen.header("authorization").unwrap(), "Bearer test-key");
    let body = seen.json();
    assert_eq!(body["model"], "google/gemini-3-flash-preview");
    assert_eq!(body["temperature"], 0);
    let content = &body["messages"][0]["content"];
    let text = content[0]["text"].as_str().unwrap();
    assert!(text.contains("Bengali (language code bn-BD)"));
    assert!(text.contains("verbatim") && text.contains("do not translate"));
    assert!(!text.contains("Spelling hints"));
    assert_eq!(content[1]["type"], "input_audio");
    let wav = decoded_audio(&content[1]["input_audio"]);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(wav.len(), 44 + SOUND.len() * 2);
}

// covers: REQ-SETU-041
#[test]
fn key_terms_go_as_spelling_hints_cut_to_the_limit() {
    let (address, log) = serve(vec![chat_answer("ok")]);
    let mut provider = OpenRouterProvider::new(
        settings("g", "google/gemini-3-flash-preview", Mode::Chat, &address).with_keyterms_max(2),
    );
    assert_eq!(provider.keyterms_max(), 2);
    let list = words(&["gearbox", "flange", "spindle", "bracket"]);
    hear(&mut provider, "en", &list, 5_000).unwrap();
    let body = log.lock().unwrap()[0].json();
    let text = body["messages"][0]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("English (language code en)"));
    assert!(text.contains("Spelling hints") && text.contains("- gearbox\n- flange\n"));
    assert!(!text.contains("spindle") && !text.contains("bracket"));
}

// covers: REQ-SETU-042
#[test]
fn an_answer_loses_only_its_surrounding_quotes_and_gives_no_word_times() {
    let (address, log) = serve(vec![
        chat_answer("  \"Close the left door.\"\n"),
        chat_answer("it's  two   words"),
    ]);
    let mut provider = chat(&address);
    let request = Request::new(&SOUND, SampleRate(16_000), "en", DurationMs(5_000));
    let heard = provider.hear_keyed(&request, 7).unwrap();
    assert_eq!(heard.heard.text.as_str(), "Close the left door.");
    assert!(heard.times.is_empty());
    assert!(!heard.provisional);
    assert_eq!(heard.heard.confidence, None);
    assert_eq!(
        hear(&mut provider, "en", &[], 5_000).unwrap(),
        "it's  two   words"
    );
    let log = log.lock().unwrap();
    assert!(
        log.iter()
            .all(|seen| seen.header("idempotency-key").is_none())
    );
}

// covers: REQ-SETU-043
#[test]
fn error_statuses_say_where_it_went_wrong() {
    let cases = [
        (400, HearFailure::Rejected { status: 400 }),
        (413, HearFailure::Rejected { status: 413 }),
        (422, HearFailure::Rejected { status: 422 }),
        (401, HearFailure::Auth { status: Some(401) }),
        (
            402,
            HearFailure::Quota {
                status: Some(402),
                retry_after_s: None,
            },
        ),
        (403, HearFailure::Auth { status: Some(403) }),
        (
            429,
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: None,
            },
        ),
        (500, HearFailure::Unavailable),
        (502, HearFailure::Unavailable),
        (503, HearFailure::Unavailable),
    ];
    let answers = cases
        .iter()
        .map(|(status, _)| canned(*status, "{\"error\":{\"message\":\"no\"}}"))
        .collect();
    let (address, _log) = serve(answers);
    let mut provider = chat(&address);
    for (status, wanted) in cases {
        assert_eq!(
            hear(&mut provider, "en", &[], 5_000),
            Err(wanted),
            "{status}"
        );
    }
}

// covers: REQ-SETU-044
#[test]
fn a_slow_server_is_timed_out_within_the_budget() {
    let mut slow = chat_answer("late");
    slow.wait_ms = 3_000;
    let (address, _log) = serve(vec![slow, chat_answer("on time")]);
    let mut provider = chat(&address);
    let started = Instant::now();
    assert_eq!(
        hear(&mut provider, "en", &[], 400),
        Err(HearFailure::TimedOut)
    );
    assert!(started.elapsed() <= Duration::from_millis(400 + DEADLINE_SLACK_MS));
    assert_eq!(hear(&mut provider, "en", &[], 5_000).unwrap(), "on time");
}

// covers: REQ-SETU-045
#[test]
fn an_empty_clip_is_refused_without_a_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let mut provider = chat(&address);
    let request = Request::new(&[], SampleRate(16_000), "en", DurationMs(1_000));
    assert_eq!(provider.hear(&request), Err(HearFailure::EmptyClip));
    let bad_language = Request::new(&SOUND, SampleRate(16_000), "e n", DurationMs(1_000));
    assert_eq!(provider.hear(&bad_language), Err(HearFailure::Refused));
    let nothing = listener.accept().map(|_| ()).unwrap_err();
    assert_eq!(nothing.kind(), ErrorKind::WouldBlock);
}

// covers: REQ-SETU-046
#[test]
fn garbage_an_empty_content_and_an_error_body_are_failures() {
    let (address, _log) = serve(vec![
        canned(200, "<html>not json</html>"),
        chat_answer(""),
        chat_answer("  \"\"  "),
        canned(200, "{\"choices\":[]}"),
        canned(200, "{\"error\":{\"code\":502,\"message\":\"down\"}}"),
        chat_answer("after all"),
    ]);
    let mut provider = chat(&address);
    for _ in 0..4 {
        assert_eq!(
            hear(&mut provider, "en", &[], 5_000),
            Err(HearFailure::Broken)
        );
    }
    assert_eq!(
        hear(&mut provider, "en", &[], 5_000),
        Err(HearFailure::Unavailable)
    );
    assert_eq!(hear(&mut provider, "en", &[], 5_000).unwrap(), "after all");
}

// covers: REQ-SETU-047
#[test]
fn a_transcription_request_names_the_language_code_and_sends_key_terms() {
    let (address, log) = serve(vec![
        canned(
            200,
            "{\"text\":\" Turn the wheel. \",\"usage\":{\"seconds\":1}}",
        ),
        canned(200, "{\"text\":\"\"}"),
    ]);
    let made = settings(
        "scribe-openrouter",
        "elevenlabs/scribe-v2",
        Mode::Transcription,
        &address,
    );
    let mut provider = OpenRouterProvider::new(made.with_keyterms_max(2));
    let list = words(&["wheel", "lever", "axle"]);
    assert_eq!(
        hear(&mut provider, "bn-BD", &list, 5_000).unwrap(),
        "Turn the wheel."
    );
    assert_eq!(hear(&mut provider, "en", &[], 5_000).unwrap(), "");
    let log = log.lock().unwrap();
    assert!(
        log[0]
            .head
            .starts_with("POST /api/v1/audio/transcriptions ")
    );
    assert_eq!(log[0].header("authorization").unwrap(), "Bearer test-key");
    let body = log[0].json();
    assert_eq!(body["model"], "elevenlabs/scribe-v2");
    assert_eq!(body["language"], "bn");
    assert_eq!(body["temperature"], 0);
    assert_eq!(body["response_format"], "json");
    assert_eq!(body["keyterms"], serde_json::json!(["wheel", "lever"]));
    assert_eq!(&decoded_audio(&body["input_audio"])[..4], b"RIFF");
    assert!(log[1].json().get("keyterms").is_none());
}

// covers: REQ-SETU-048
#[test]
fn application_headers_are_sent_only_when_set_and_nothing_secret_is_shown() {
    let (address, log) = serve(vec![chat_answer("one"), chat_answer("two")]);
    let mut plain = chat(&address);
    hear(&mut plain, "en", &words(&["gearbox"]), 5_000).unwrap();
    let made = settings(
        "named",
        "google/gemini-3-flash-preview",
        Mode::Chat,
        &address,
    )
    .with_app(Some("https://app.example"), Some("Example App"))
    .unwrap();
    let mut titled = OpenRouterProvider::new(made);
    hear(&mut titled, "en", &[], 5_000).unwrap();
    let log = log.lock().unwrap();
    assert!(log[0].header("http-referer").is_none() && log[0].header("x-title").is_none());
    assert_eq!(
        log[1].header("http-referer").unwrap(),
        "https://app.example"
    );
    assert_eq!(log[1].header("x-title").unwrap(), "Example App");
    assert_eq!(titled.name(), "named");
    let shown = format!("{plain:?}");
    assert!(!shown.contains("test-key") && !shown.contains("gearbox"));
    let bad = settings("n", "m/x", Mode::Chat, &address).with_app(Some("a\nb"), None);
    assert!(bad.is_err());
}

// covers: REQ-SETU-049
#[test]
fn two_instances_with_different_models_serve_one_router() {
    let (address, log) = serve(vec![canned(503, "{}"), chat_answer("Fold the paper.")]);
    let scribe = settings(
        "scribe-openrouter",
        "elevenlabs/scribe-v2",
        Mode::Transcription,
        &address,
    );
    let providers: Vec<Box<dyn Provider>> = vec![
        Box::new(OpenRouterProvider::new(scribe)),
        Box::new(chat(&address)),
    ];
    let order = RouterSettings::in_order(&["scribe-openrouter", "gemini-openrouter"]);
    let mut router = Router::new(providers, order, Box::new(SystemClock::new())).unwrap();
    assert_eq!(
        hear(&mut router, "en", &[], 5_000).unwrap(),
        "Fold the paper."
    );
    let log = log.lock().unwrap();
    assert!(log[0].head.contains("/audio/transcriptions"));
    assert!(log[1].head.contains("/chat/completions"));
}
