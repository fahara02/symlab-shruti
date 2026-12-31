//! The JSON recogniser against fake servers on this computer, in two shapes a real provider may
//! have: (A) a raw WAV body with the language in the query and a bearer key, answering text,
//! words with confidences and a provisional flag; (B) a multipart form with a key header,
//! fixed fields per recogniser and per language and a repeated word list, answering words and
//! spacings with log-probabilities. What it sends, what it makes of each answer, and that it
//! keeps the recogniser contract.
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
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)]

#[path = "../http/server.rs"]
#[allow(dead_code)]
mod server;

use std::time::Duration;

use server::{Reply, Seen, Server, failing, failure_statuses, nobody, not_tls};
use shruti_core::{DurationMs, SampleRate};
use shruti_hear::contract::{ContractInput, check};
use shruti_hear::{
    AnswerPaths, Body, Field, HearFailure, HeardTimed, HttpJsonRecogniser, HttpJsonSettings,
    HttpSetupError, Recognise, Request, Secret, Sent, SystemClock,
};

const KEY: &str = "test-key-never-shown";

fn json(status: u16, body: &str) -> Reply {
    Reply::Json(status, body.to_owned())
}

/// Shape A: `POST {url}/transcribe?language=en`, raw WAV, `Authorization: Bearer <key>`.
fn shape_a(address: &str) -> HttpJsonRecogniser {
    let mut answer = AnswerPaths::new("text");
    answer.words = Some("words".to_owned());
    answer.word_confidence = Some("confidence".to_owned());
    answer.provisional = Some("provisional".to_owned());
    answer.silence = Some("silence".to_owned());
    let settings = HttpJsonSettings::new(&format!("{address}/transcribe"))
        .and_then(|settings| settings.with_language(Sent::Query, "language"))
        .and_then(|settings| settings.with_key("Authorization", "Bearer ", secret()))
        .and_then(|settings| settings.with_answer(answer))
        .unwrap();
    HttpJsonRecogniser::new(settings).unwrap()
}

/// Shape B: a multipart form with `file`, `model_id`, `language_code`, repeated `keyterms` and
/// fixed fields; the key in `x-api-key` without prefix.
fn shape_b(address: &str) -> HttpJsonRecogniser {
    let mut answer = AnswerPaths::new("text");
    answer.words = Some("words".to_owned());
    answer.word_type = Some("type".to_owned());
    answer.word_type_spacing = Some("spacing".to_owned());
    answer.word_logprob = Some("logprob".to_owned());
    answer.word_start = Some("start".to_owned());
    answer.word_end = Some("end".to_owned());
    let settings = HttpJsonSettings::new(&format!("{address}/v1/speech-to-text"))
        .and_then(|settings| settings.with_body(Body::multipart("file")))
        .and_then(|settings| settings.with_language(Sent::Form, "language_code"))
        .and_then(|settings| settings.with_language_code("en", "eng"))
        .and_then(|settings| settings.with_key("x-api-key", "", secret()))
        .and_then(|settings| settings.with_field(Field::form("model_id", "model-one")))
        .and_then(|settings| settings.with_field(Field::form("temperature", "0")))
        .and_then(|settings| settings.with_field(Field::form("timestamps_granularity", "word")))
        .and_then(|settings| {
            settings.with_language_field("en", Field::form("numbers_format", "digits"))
        })
        .and_then(|settings| settings.with_word_list(Sent::Form, "keyterms"))
        .map(|settings| settings.without_word_list_for("bn"))
        .and_then(|settings| settings.with_answer(answer))
        .unwrap();
    HttpJsonRecogniser::new(settings).unwrap()
}

fn secret() -> Secret {
    Secret::new(KEY.to_owned()).unwrap()
}

fn hear_in(
    recogniser: &mut HttpJsonRecogniser,
    language: &str,
    budget_ms: u64,
) -> Result<HeardTimed, HearFailure> {
    let words = vec!["valve".to_owned(), "water".to_owned()];
    let sound = vec![300_i16; 16_000];
    let mut request = Request::new(&sound, SampleRate(16_000), language, DurationMs(budget_ms));
    request.words = &words;
    recogniser.hear_keyed(&request, 7)
}

fn hear(recogniser: &mut HttpJsonRecogniser) -> Result<HeardTimed, HearFailure> {
    hear_in(recogniser, "en", 5_000)
}

/// Every value of a repeated text field of the multipart body.
fn fields(seen: &Seen, name: &str) -> Vec<String> {
    let text = String::from_utf8_lossy(&seen.body);
    let marker = format!("name=\"{name}\"\r\n\r\n");
    text.match_indices(&marker)
        .map(|(start, _)| {
            let value = &text[start + marker.len()..];
            value[..value.find("\r\n").unwrap()].to_owned()
        })
        .collect()
}

// covers: REQ-HTTPJSON-001
#[test]
fn shape_a_sends_raw_sound_with_the_language_in_the_query_and_a_bearer_key() {
    let server = Server::start(|_| json(200, r#"{"text":"no water"}"#));
    let mut recogniser = shape_a(&server.address);
    hear_in(&mut recogniser, "en-GB", 5_000).unwrap();
    let seen = &server.seen()[0];
    assert!(
        seen.line
            .starts_with("POST /transcribe?language=en HTTP/1.1"),
        "{}",
        seen.line
    );
    assert_eq!(seen.header("content-type"), Some("audio/wav"));
    assert_eq!(
        seen.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(&seen.body[..4], b"RIFF");
    assert_eq!(seen.body.len(), 44 + 32_000, "the WAV is the whole body");
}

// covers: REQ-HTTPJSON-002
#[test]
fn shape_a_reads_text_words_confidence_and_the_provisional_flag() {
    let answer = r#"{"text":"no water seen","words":[{"text":"no","confidence":0.9},
        {"text":"water","confidence":0.75},{"text":"seen"}],"provisional":true,"model":"x"}"#;
    let server = Server::start(move |_| json(200, answer));
    let heard = hear(&mut shape_a(&server.address)).unwrap();
    assert_eq!(heard.heard.text.as_str(), "no water seen");
    assert_eq!(
        heard.heard.confidence.map(|value| value.get()),
        Some(750),
        "the lowest"
    );
    assert!(heard.provisional);
    assert!(heard.times.is_empty(), "no times were given");
}

// covers: REQ-HTTPJSON-004
#[test]
fn empty_text_or_the_silence_flag_is_silence_not_an_error() {
    for answer in [
        r#"{"text":"","silence":true}"#,
        r#"{"silence":true}"#,
        r#"{"text":"   "}"#,
        r#"{"text":"no water","silence":true}"#,
    ] {
        let server = Server::start(move |_| json(200, answer));
        let heard = hear(&mut shape_a(&server.address)).unwrap();
        assert!(heard.heard.text.as_str().is_empty(), "{answer}");
        assert!(heard.times.is_empty() && heard.heard.confidence.is_none());
    }
    let server = Server::start(|_| json(200, r#"{"words":[]}"#));
    assert_eq!(
        hear(&mut shape_a(&server.address)).err(),
        Some(HearFailure::Broken)
    );
}

// covers: REQ-HTTPJSON-003
#[test]
fn words_that_are_not_the_texts_words_are_dropped_and_the_text_kept() {
    for answer in [
        r#"{"text":"no water","words":[{"text":"no","confidence":0.2},{"text":"later"}]}"#,
        r#"{"text":"no water","words":[{"text":"no","confidence":0.2}]}"#,
        r#"{"text":"no","words":[{"text":"no"},{"text":"water","confidence":0.2}]}"#,
        r#"{"text":"no water","words":[{"text":"no"},{"confidence":0.2}]}"#,
    ] {
        let server = Server::start(move |_| json(200, answer));
        let heard = hear(&mut shape_a(&server.address)).unwrap();
        assert!(!heard.heard.text.as_str().is_empty(), "{answer}");
        assert_eq!(
            heard.heard.confidence, None,
            "{answer}: confidences dropped"
        );
        assert!(heard.times.is_empty(), "{answer}");
    }
}

// covers: REQ-HTTPJSON-005
#[test]
fn any_status_but_200_is_a_typed_failure() {
    let cases = [
        (201, HearFailure::Broken),
        (400, HearFailure::Rejected { status: 400 }),
        (401, HearFailure::Auth { status: Some(401) }),
        (408, HearFailure::TimedOut),
        (422, HearFailure::Rejected { status: 422 }),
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
        let server = Server::start(move |_| json(status, r#"{"text":"no water"}"#));
        assert_eq!(
            hear(&mut shape_a(&server.address)).err(),
            Some(failure),
            "{status}"
        );
        assert_eq!(server.seen().len(), 1, "{status}: sent once");
    }
    assert_eq!(
        hear(&mut shape_a(&nobody())).err(),
        Some(HearFailure::Unavailable)
    );
    let slow = Server::start(|_| Reply::Slow(Duration::from_secs(3), 200, "{}".to_owned()));
    let mut recogniser = shape_a(&slow.address);
    assert_eq!(
        hear_in(&mut recogniser, "en", 300).err(),
        Some(HearFailure::TimedOut)
    );
    let huge = Server::start(|_| Reply::Huge(2_000_000));
    assert_eq!(
        hear(&mut shape_a(&huge.address)).err(),
        Some(HearFailure::Broken)
    );
}

// covers: REQ-HTTPJSON-001
#[test]
fn shape_b_sends_a_form_with_fields_per_recogniser_and_per_language() {
    let server = Server::start(|_| json(200, r#"{"text":"no water","words":[]}"#));
    let mut recogniser = shape_b(&server.address);
    hear_in(&mut recogniser, "en", 5_000).unwrap();
    hear_in(&mut recogniser, "bn", 5_000).unwrap();
    let seen = server.seen();
    let (english, bangla) = (&seen[0], &seen[1]);
    assert!(english.line.starts_with("POST /v1/speech-to-text HTTP/1.1"));
    assert_eq!(english.header("x-api-key"), Some(KEY), "no prefix");
    assert_eq!(english.header("authorization"), None);
    assert!(
        english
            .header("content-type")
            .unwrap()
            .starts_with("multipart/form-data")
    );
    let text = String::from_utf8_lossy(&english.body).into_owned();
    assert!(text.contains("name=\"file\"; filename=\"audio.wav\""));
    assert!(english.file().unwrap().starts_with(b"RIFF"));
    assert_eq!(fields(english, "model_id"), ["model-one"]);
    assert_eq!(
        fields(english, "language_code"),
        ["eng"],
        "the provider's code"
    );
    assert_eq!(fields(english, "temperature"), ["0"]);
    assert_eq!(fields(english, "timestamps_granularity"), ["word"]);
    assert_eq!(
        fields(english, "numbers_format"),
        ["digits"],
        "for English only"
    );
    assert_eq!(
        fields(english, "keyterms"),
        ["valve", "water"],
        "one field per word"
    );
    assert_eq!(
        fields(bangla, "language_code"),
        ["bn"],
        "its own code without a mapping"
    );
    assert!(fields(bangla, "numbers_format").is_empty());
    assert!(
        fields(bangla, "keyterms").is_empty(),
        "the word list is off for it"
    );
    assert_eq!(fields(bangla, "model_id"), ["model-one"]);
}

const SHAPE_B_ANSWER: &str = r#"{"language_code":"eng","text":"No water, don't.","words":[
    {"text":"No","type":"word","logprob":-0.105,"start":0.0,"end":0.2},
    {"text":" ","type":"spacing","start":0.2,"end":0.25},
    {"text":"(cough)","type":"audio_event","start":0.25,"end":0.4},
    {"text":"water,","type":"word","logprob":-0.693,"start":0.4,"end":0.7},
    {"text":" ","type":"spacing"},
    {"text":"don","type":"word","logprob":0,"start":0.7,"end":0.8},
    {"text":"'t.","type":"word","logprob":-0.01,"start":0.8,"end":0.95}]}"#;

// covers: REQ-HTTPJSON-002
#[test]
fn shape_b_joins_pieces_skips_events_and_reads_log_probabilities() {
    let server = Server::start(|_| json(200, SHAPE_B_ANSWER));
    let heard = hear(&mut shape_b(&server.address)).unwrap();
    assert_eq!(heard.heard.text.as_str(), "No water, don't.");
    let times: Vec<(u32, u32)> = heard
        .times
        .iter()
        .map(|time| (time.start_ms, time.end_ms))
        .collect();
    assert_eq!(
        times,
        [(0, 200), (400, 700), (700, 950)],
        "pieces joined, events skipped"
    );
    let confidence = heard.heard.confidence.unwrap().get();
    assert!(
        confidence.abs_diff(500) <= 1,
        "exp(-0.693) is the lowest: {confidence}"
    );
    assert!(!heard.provisional);
}

// covers: REQ-HTTPJSON-003
#[test]
fn shape_b_drops_words_that_do_not_join_into_the_text() {
    let answer = SHAPE_B_ANSWER.replace(r#""text":"'t.""#, r#""text":"t.""#);
    let server = Server::start(move |_| json(200, &answer));
    let heard = hear(&mut shape_b(&server.address)).unwrap();
    assert_eq!(heard.heard.text.as_str(), "No water, don't.");
    assert!(heard.times.is_empty());
    assert_eq!(heard.heard.confidence, None);
}

// covers: REQ-HTTPJSON-005
#[test]
fn settings_that_cannot_be_sent_are_refused() {
    let raw = HttpJsonSettings::new("http://127.0.0.1:9/x").unwrap();
    let with_form = raw
        .clone()
        .with_field(Field::form("model_id", "m"))
        .unwrap();
    assert_eq!(
        HttpJsonRecogniser::new(with_form).err(),
        Some(HttpSetupError::BadField)
    );
    let far = HttpJsonSettings::new("http://speech.example/x").unwrap();
    assert_eq!(
        HttpJsonRecogniser::new(far.clone()).err(),
        Some(HttpSetupError::PlainHttp)
    );
    assert!(HttpJsonRecogniser::new(far.allow_plain_http(true)).is_ok());
    assert_eq!(
        raw.clone().with_field(Field::query("a\"b", "1")).err(),
        Some(HttpSetupError::BadField)
    );
    assert_eq!(
        raw.clone().with_key("Bad Name", "", secret()).err(),
        Some(HttpSetupError::BadHeader)
    );
    let mut answer = AnswerPaths::new("text");
    answer.words = Some("has space".to_owned());
    assert_eq!(
        raw.clone().with_answer(answer).err(),
        Some(HttpSetupError::BadAnswerPath)
    );
    assert_eq!(
        raw.clone().with_word_list_max(0).err(),
        Some(HttpSetupError::BadLimit)
    );
    assert_eq!(
        HttpJsonSettings::new("https://speech.example/x?key=1").err(),
        Some(HttpSetupError::BadAddress)
    );
}

// covers: REQ-HTTPJSON-005
#[test]
fn no_key_shows_in_debug() {
    let recogniser = shape_b("http://127.0.0.1:9");
    let shown = format!("{recogniser:?}");
    assert!(!shown.contains(KEY));
    assert!(shown.contains("redacted"));
}

// covers: REQ-HTTPJSON-006
#[test]
fn both_shapes_keep_the_recogniser_contract() {
    let a = Server::start(|seen| {
        if seen.body.len() <= 44 {
            return json(400, "{}");
        }
        json(
            200,
            r#"{"text":"no water seen","words":[{"text":"no"},{"text":"water"}]}"#,
        )
    });
    let b = Server::start(|_| {
        json(
            200,
            r#"{"text":"no water seen","words":[{"text":"no","type":"word","start":0.1,"end":0.3},
            {"text":" ","type":"spacing"},{"text":"water","type":"word","start":0.3,"end":0.6},
            {"text":" ","type":"spacing"},{"text":"seen","type":"word","start":0.6,"end":0.9}]}"#,
        )
    });
    let clock = SystemClock::new();
    let input = ContractInput {
        expected: Some("no water seen".to_owned()),
        budget: DurationMs(5_000),
        words: vec!["valve".to_owned()],
        ..ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en")
    };
    assert_eq!(check(&mut shape_a(&a.address), &clock, &input), Ok(()));
    assert_eq!(check(&mut shape_b(&b.address), &clock, &input), Ok(()));
}

// covers: REQ-FAIL-003
#[test]
fn every_failure_is_named_with_its_reason_and_status() {
    for (status, retry_after, wanted) in failure_statuses() {
        let server = Server::start(move |_| failing(status, retry_after));
        assert_eq!(
            hear(&mut shape_a(&server.address)).err(),
            Some(wanted),
            "{status}"
        );
        assert_eq!(server.seen().len(), 1, "{status}: sent once");
    }
    assert_eq!(
        hear(&mut shape_a(&nobody())).err(),
        Some(HearFailure::Unavailable)
    );
    assert_eq!(hear(&mut shape_a(&not_tls())).err(), Some(HearFailure::Tls));
}

// covers: REQ-SPEAKERS-005
#[test]
fn a_words_speaker_label_becomes_speaker_turns_only_when_asked() {
    let answer = r#"{"text":"no water seen","words":[
        {"text":"no","type":"word","start":0.1,"end":0.3,"speaker_id":"speaker_0"},
        {"text":" ","type":"spacing","speaker_id":"speaker_0"},
        {"text":"water","type":"word","start":0.3,"end":0.6,"speaker_id":"speaker_0"},
        {"text":" ","type":"spacing"},
        {"text":"seen","type":"word","start":0.6,"end":0.9,"speaker_id":"speaker_1"}]}"#;
    let server = Server::start(move |_| json(200, answer));
    let words = vec!["valve".to_owned()];
    let sound = vec![300_i16; 16_000];
    let mut request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(5_000));
    request.words = &words;
    let mut plain = shape_b(&server.address);
    let unasked = plain.hear_diarized(&request, 1).unwrap();
    assert!(unasked.turns.is_empty(), "off unless a speaker path is set");
    let settings = plain
        .settings()
        .clone()
        .with_word_speaker("speaker_id")
        .unwrap();
    let mut asked = HttpJsonRecogniser::new(settings).unwrap();
    let heard = asked.hear_diarized(&request, 1).unwrap();
    assert_eq!(heard.timed.heard.text.as_str(), "no water seen");
    let turns: Vec<(u32, u32, &str)> = heard
        .turns
        .iter()
        .map(|turn| (turn.from_word, turn.to_word, turn.label.as_str()))
        .collect();
    assert_eq!(turns, vec![(0, 1, "speaker_0"), (2, 2, "speaker_1")]);
    assert_eq!(
        HttpJsonSettings::new("http://127.0.0.1:9/x")
            .unwrap()
            .with_word_speaker("two words"),
        Err(HttpSetupError::BadAnswerPath)
    );
}
