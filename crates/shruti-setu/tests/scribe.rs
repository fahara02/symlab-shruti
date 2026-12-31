//! The ElevenLabs Speech to Text provider against a fake server on this computer: what it
//! sends, what it makes of each answer, and that it keeps the recogniser contract.
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate, WordTime};
use shruti_hear::contract::{ContractInput, DEADLINE_SLACK_MS, check};
use shruti_hear::{Compressed, HearFailure, Recognise, Request, Secret, SoundFormat, SystemClock};
use shruti_setu::Provider;
use shruti_setu::providers::{ScribeProvider, ScribeSettings};

const KEY: &str = "test-key-never-shown";
const TIMED: &str = r#"{"language_code":"en","language_probability":0.98,
  "text":"No water seen.","words":[
    {"text":"No","type":"word","start":0.0,"end":0.25,"logprob":-0.1},
    {"text":" ","type":"spacing","start":0.25,"end":0.25,"logprob":0.0},
    {"text":"water","type":"word","start":0.25,"end":0.6,"logprob":-0.2},
    {"text":" ","type":"spacing","start":0.6,"end":0.6,"logprob":0.0},
    {"text":"seen.","type":"word","start":0.6,"end":0.98,"logprob":-0.1}]}"#;

/// One request as it came.
#[derive(Clone, Debug, Default)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    /// Every value of a text field of the multipart body, in order.
    fn fields(&self, name: &str) -> Vec<String> {
        let text = String::from_utf8_lossy(&self.body);
        let marker = format!("name=\"{name}\"\r\n\r\n");
        text.match_indices(&marker)
            .map(|(at, _)| {
                let start = at + marker.len();
                let end = text[start..].find("\r\n").unwrap() + start;
                text[start..end].to_owned()
            })
            .collect()
    }
}

/// A server that answers every request with `status`, `body` after `wait`.
struct Server {
    address: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start(status: u16, body: &str, wait: Duration) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        let body = body.to_owned();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ignored = serve(stream, (status, &body, wait), &kept);
            }
        });
        Server { address, seen }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(
    stream: TcpStream,
    (status, body, wait): (u16, &str, Duration),
    kept: &Mutex<Vec<Seen>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let mut seen = Seen::default();
    reader.read_line(&mut seen.line)?;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let header = (name.trim().to_lowercase(), value.trim().to_owned());
            seen.headers.push(header);
        }
    }
    if seen.header("expect") == Some("100-continue") {
        writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let length = seen
        .header("content-length")
        .map_or(0, |v| v.parse().unwrap());
    seen.body = vec![0; length];
    reader.read_exact(&mut seen.body)?;
    kept.lock().unwrap().push(seen);
    thread::sleep(wait);
    let head = format!(
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    writer.write_all(head.as_bytes())?;
    writer.write_all(body.as_bytes())?;
    writer.flush()
}

fn provider(address: &str) -> ScribeProvider {
    let settings = ScribeSettings::new(Secret::new(KEY.to_owned()).unwrap())
        .with_address(address)
        .unwrap()
        .with_keyterms_max(2)
        .unwrap();
    ScribeProvider::new(settings)
}

fn answering(status: u16, body: &str) -> (Server, ScribeProvider) {
    let server = Server::start(status, body, Duration::ZERO);
    let provider = provider(&server.address);
    (server, provider)
}

fn hear(provider: &mut ScribeProvider, budget_ms: u64) -> Result<String, HearFailure> {
    let words = vec![
        "valve".to_owned(),
        "a [b]".to_owned(),
        "water".to_owned(),
        "pump".to_owned(),
    ];
    let sound = vec![300_i16; 16_000];
    let mut request = Request::new(&sound, SampleRate(16_000), "en-GB", DurationMs(budget_ms));
    request.words = &words;
    provider
        .hear_keyed(&request, 7)
        .map(|heard| heard.heard.text.as_str().to_owned())
}

// covers: REQ-SETU-010
#[test]
fn the_words_and_their_times_are_read_from_the_answer() {
    let (_server, mut provider) = answering(200, TIMED);
    let sound = vec![300_i16; 16_000];
    let request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(5_000));
    let heard = provider.hear_keyed(&request, 7).unwrap();
    assert_eq!(heard.heard.text.as_str(), "No water seen.");
    assert_eq!(heard.heard.confidence, None);
    let wanted =
        [(0, 250), (250, 600), (600, 980)].map(|(start_ms, end_ms)| WordTime { start_ms, end_ms });
    assert_eq!(heard.times, wanted);
    assert_eq!(
        provider.hear(&request).unwrap().text.as_str(),
        "No water seen."
    );
}

// covers: REQ-SETU-011
#[test]
fn the_form_forces_the_language_cuts_the_key_terms_and_carries_the_key() {
    let (server, mut provider) = answering(200, TIMED);
    hear(&mut provider, 5_000).unwrap();
    let seen = &server.seen()[0];
    assert!(seen.line.starts_with("POST /v1/speech-to-text "));
    assert_eq!(seen.header("xi-api-key"), Some(KEY));
    assert_eq!(seen.header("idempotency-key"), None);
    let wanted: [(&str, &[&str]); 5] = [
        ("model_id", &["scribe_v3"]),
        ("language_code", &["en"]),
        ("timestamps_granularity", &["word"]),
        ("tag_audio_events", &["false"]),
        ("keyterms", &["valve", "water"]),
    ];
    for (name, values) in wanted {
        assert_eq!(seen.fields(name), values, "{name}");
    }
    let body = String::from_utf8_lossy(&seen.body);
    assert!(body.contains("name=\"file\"; filename=\"clip.wav\"\r\nContent-Type: audio/wav"));
}

// covers: REQ-SANKSHEP-008
#[test]
fn a_sankshep_part_goes_as_its_ogg_file_only_where_ogg_opus_is_accepted() {
    let ogg = b"OggS-not-really".to_vec();
    let sound = vec![300_i16; 16_000];
    let request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(5_000))
        .with_compressed(Compressed::ogg_opus(&ogg));
    let (server, mut provider) = answering(200, TIMED);
    assert_eq!(
        provider.accepts(),
        &[SoundFormat::Pcm16, SoundFormat::OggOpus]
    );
    provider.hear_keyed(&request, 7).unwrap();
    let body = String::from_utf8_lossy(&server.seen()[0].body).into_owned();
    assert!(
        body.contains("filename=\"clip.ogg\"\r\nContent-Type: audio/ogg\r\n\r\nOggS-not-really")
    );
    let server = Server::start(200, TIMED, Duration::ZERO);
    let settings = ScribeSettings::new(Secret::new(KEY.to_owned()).unwrap())
        .with_address(&server.address)
        .unwrap()
        .with_accepts(&[SoundFormat::Pcm16]);
    ScribeProvider::new(settings)
        .hear_keyed(&request, 7)
        .unwrap();
    let body = String::from_utf8_lossy(&server.seen()[0].body).into_owned();
    assert!(body.contains("filename=\"clip.wav\"\r\nContent-Type: audio/wav"));
}

// covers: REQ-SETU-012
#[test]
fn statuses_say_where_it_went_wrong() {
    let detail = r#"{"detail":{"status":"x","message":"no"}}"#;
    for (status, wanted) in [
        (401, HearFailure::Auth { status: Some(401) }),
        (403, HearFailure::Auth { status: Some(403) }),
        (422, HearFailure::Rejected { status: 422 }),
        (400, HearFailure::Rejected { status: 400 }),
        (
            429,
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: None,
            },
        ),
        (500, HearFailure::Unavailable),
        (503, HearFailure::Unavailable),
    ] {
        let (_server, mut provider) = answering(status, detail);
        assert_eq!(hear(&mut provider, 5_000), Err(wanted), "{status}");
    }
}

// covers: REQ-SETU-013
#[test]
fn a_slow_service_times_out_within_the_budget() {
    let server = Server::start(200, TIMED, Duration::from_millis(3_000));
    let mut provider = provider(&server.address);
    let started = Instant::now();
    assert_eq!(hear(&mut provider, 300), Err(HearFailure::TimedOut));
    assert!(started.elapsed() < Duration::from_millis(300 + DEADLINE_SLACK_MS));
}

// covers: REQ-SETU-014
#[test]
fn an_empty_clip_is_refused_without_a_request() {
    let (server, mut provider) = answering(200, TIMED);
    let request = Request::new(&[], SampleRate(16_000), "en", DurationMs(5_000));
    assert_eq!(provider.hear(&request), Err(HearFailure::EmptyClip));
    assert_eq!(
        provider.hear_keyed(&request, 1),
        Err(HearFailure::EmptyClip)
    );
    assert!(server.seen().is_empty());
}

// covers: REQ-SETU-015
#[test]
fn an_answer_that_is_not_one_is_broken() {
    for body in ["not json", "{\"words\":[]}", "[1,2]"] {
        let (_server, mut provider) = answering(200, body);
        assert_eq!(
            hear(&mut provider, 5_000),
            Err(HearFailure::Broken),
            "{body}"
        );
    }
}

// covers: REQ-SETU-016
#[test]
fn the_provider_keeps_the_recogniser_contract() {
    let (_server, mut provider) = answering(200, TIMED);
    let clock = SystemClock::new();
    let mut input = ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en");
    input.budget = DurationMs(5_000);
    assert_eq!(check(&mut provider, &clock, &input), Ok(()));
}

// covers: REQ-SETU-017
#[test]
fn the_name_and_limit_are_set_and_no_key_or_word_shows() {
    let (_server, mut provider) = answering(401, "{}");
    assert_eq!(provider.name(), "scribe");
    assert_eq!(provider.keyterms_max(), 2);
    let failure = hear(&mut provider, 5_000).unwrap_err();
    let shown = format!("{provider:?} {failure} {failure:?}");
    for hidden in [KEY, "valve", "water"] {
        assert!(!shown.contains(hidden), "{hidden}");
    }
    let named = ScribeSettings::new(Secret::new(KEY.to_owned()).unwrap())
        .with_name("scribe-eu")
        .unwrap();
    assert_eq!(ScribeProvider::new(named).name(), "scribe-eu");
}

// covers: REQ-SPEAKERS-002
#[test]
fn diarization_is_asked_for_only_when_set_and_its_speakers_pass_through() {
    const SPOKEN: &str = r#"{"text":"No water seen","words":[
      {"text":"No","type":"word","start":0.0,"end":0.25,"speaker_id":"speaker_0"},
      {"text":" ","type":"spacing","start":0.25,"end":0.25,"speaker_id":"speaker_0"},
      {"text":"water","type":"word","start":0.25,"end":0.6,"speaker_id":"speaker_1"},
      {"text":" ","type":"spacing","start":0.6,"end":0.6,"speaker_id":"speaker_1"},
      {"text":"seen","type":"word","start":0.6,"end":0.9,"speaker_id":"speaker_1"}]}"#;
    let server = Server::start(200, SPOKEN, Duration::ZERO);
    let sound = vec![300_i16; 16_000];
    let request = Request::new(&sound, SampleRate(16_000), "en", DurationMs(5_000));
    let mut plain = provider(&server.address);
    assert!(!plain.settings().diarize());
    let unasked = plain.hear_diarized(&request, 7).unwrap();
    assert!(unasked.turns.is_empty(), "no turns unless asked");
    assert!(server.seen()[0].fields("diarize").is_empty());
    let settings = plain.settings().clone().with_diarize(true);
    let mut asked = ScribeProvider::new(settings);
    let heard = asked.hear_diarized(&request, 7).unwrap();
    assert_eq!(server.seen()[1].fields("diarize"), ["true"]);
    let turns: Vec<(u32, u32, &str)> = heard
        .turns
        .iter()
        .map(|turn| (turn.from_word, turn.to_word, turn.label.as_str()))
        .collect();
    assert_eq!(turns, vec![(0, 0, "speaker_0"), (1, 2, "speaker_1")]);
    assert_eq!(heard.timed.heard.text.as_str(), "No water seen");
}
