//! The Deepgram provider against a fake Deepgram on this computer: what it sends, how it reads
//! the answer, and how each way of going wrong is named.
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::as_conversions,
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

use shruti_core::{DurationMs, Permille, SampleRate, WordTime};
use shruti_hear::contract::DEADLINE_SLACK_MS;
use shruti_hear::{
    Compressed, HearFailure, HttpSetupError, Recognise, Request, Secret, SoundFormat,
};
use shruti_setu::Provider;
use shruti_setu::providers::{DeepgramProvider, DeepgramSettings};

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

    /// The query's pairs, as sent (not decoded).
    fn params(&self) -> Vec<(String, String)> {
        let target = self.line.split(' ').nth(1).unwrap_or_default();
        let query = target
            .split_once('?')
            .map(|(_, query)| query)
            .unwrap_or_default();
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }

    fn values(&self, name: &str) -> Vec<String> {
        self.params()
            .into_iter()
            .filter(|(found, _)| found == name)
            .map(|(_, value)| value)
            .collect()
    }
}

/// How to answer: a status and a body, after a wait.
struct Reply {
    wait: Duration,
    status: u16,
    body: String,
}

fn reply(status: u16, body: &str) -> Reply {
    Reply {
        wait: Duration::ZERO,
        status,
        body: body.to_owned(),
    }
}

/// A fake Deepgram: one connection at a time, each answered by `rule` and closed.
struct Server {
    address: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn start(rule: impl Fn(&Seen) -> Reply + Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1/listen", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ignored = serve(stream, &rule, &kept);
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
    rule: &impl Fn(&Seen) -> Reply,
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
            seen.headers
                .push((name.trim().to_lowercase(), value.trim().to_owned()));
        }
    }
    let length: usize = seen
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    seen.body = vec![0; length];
    reader.read_exact(&mut seen.body)?;
    let answer = rule(&seen);
    kept.lock().unwrap().push(seen);
    thread::sleep(answer.wait);
    let head = format!(
        "HTTP/1.1 {} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        answer.status,
        answer.body.len()
    );
    writer.write_all(head.as_bytes())?;
    writer.write_all(answer.body.as_bytes())?;
    writer.flush()
}

const ANSWER: &str = r#"{"metadata":{"request_id":"r1"},"results":{"channels":[{"alternatives":[
    {"transcript":"Open the valve.","confidence":0.98765,"words":[
    {"word":"open","start":0.08,"end":0.4,"confidence":0.99,"punctuated_word":"Open"},
    {"word":"the","start":0.4,"end":0.52,"confidence":0.97,"punctuated_word":"the"},
    {"word":"valve","start":0.52,"end":1.1,"confidence":0.95,"punctuated_word":"valve."}]}]}]}}"#;

fn settings(address: &str) -> DeepgramSettings {
    DeepgramSettings::new(Secret::new("test-key".to_owned()).unwrap())
        .with_address(address)
        .unwrap()
}

fn provider(server: &Server) -> DeepgramProvider {
    DeepgramProvider::new(settings(&server.address))
}

const SOUND: [i16; 4] = [1, -1, 300, -300];

fn request<'a>(language: &'a str, words: &'a [String], budget_ms: u64) -> Request<'a> {
    let mut request = Request::new(&SOUND, SampleRate(16_000), language, DurationMs(budget_ms));
    request.words = words;
    request
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

// covers: REQ-SETU-020
#[test]
fn the_first_alternative_becomes_text_confidence_and_word_times() {
    let server = Server::start(|_| reply(200, ANSWER));
    let mut provider = provider(&server);
    let timed = provider.hear_keyed(&request("en", &[], 5_000), 7).unwrap();
    assert_eq!(timed.heard.text.as_str(), "Open the valve.");
    assert_eq!(timed.heard.confidence, Permille::new(987));
    let wanted = [(80, 400), (400, 520), (520, 1_100)]
        .map(|(start_ms, end_ms)| WordTime { start_ms, end_ms });
    assert_eq!(timed.times, wanted);
    assert!(!timed.provisional);
    let heard = provider.hear(&request("en", &[], 5_000)).unwrap();
    assert_eq!(heard, timed.heard);
    let silent = r#"{"results":{"channels":[{"alternatives":[{"transcript":"","words":[]}]}]}}"#;
    let server = Server::start(move |_| reply(200, silent));
    let timed = self::provider(&server)
        .hear_keyed(&request("en", &[], 5_000), 1)
        .unwrap();
    assert_eq!(timed.heard.text.as_str(), "");
    assert_eq!(timed.heard.confidence, None);
}

// covers: REQ-SANKSHEP-008
#[test]
fn a_sankshep_part_goes_to_deepgram_as_its_ogg_file_only_where_accepted() {
    let ogg = b"OggS-file".to_vec();
    let compressed = request("en", &[], 5_000).with_compressed(Compressed::ogg_opus(&ogg));
    let server = Server::start(|_| reply(200, ANSWER));
    let mut provider = provider(&server);
    assert_eq!(
        provider.accepts(),
        &[SoundFormat::Pcm16, SoundFormat::OggOpus]
    );
    provider.hear_keyed(&compressed, 1).unwrap();
    let seen = &server.seen()[0];
    assert_eq!(seen.header("content-type"), Some("audio/ogg"));
    assert_eq!(seen.body, ogg);
    let server = Server::start(|_| reply(200, ANSWER));
    let pcm_only = settings(&server.address).with_accepts(&[SoundFormat::Pcm16]);
    DeepgramProvider::new(pcm_only)
        .hear_keyed(&compressed, 1)
        .unwrap();
    assert_eq!(server.seen()[0].header("content-type"), Some("audio/wav"));
}

// covers: REQ-SETU-021
#[test]
fn the_language_is_forced_and_the_key_and_sound_are_sent() {
    let server = Server::start(|_| reply(200, ANSWER));
    provider(&server)
        .hear(&request("en-GB", &[], 5_000))
        .unwrap();
    let seen = &server.seen()[0];
    assert!(seen.line.starts_with("POST /v1/listen?"), "{}", seen.line);
    for (name, wanted) in [
        ("model", "nova-3"),
        ("language", "en-GB"),
        ("smart_format", "true"),
    ] {
        assert_eq!(seen.values(name), [wanted], "{name}");
    }
    assert!(seen.values("detect_language").is_empty());
    assert_eq!(seen.header("authorization"), Some("Token test-key"));
    assert_eq!(seen.header("content-type"), Some("audio/wav"));
    assert_wav(&seen.body);
}

/// The body is the clip as 16-bit mono WAV at 16 kHz.
fn assert_wav(body: &[u8]) {
    assert_eq!(body.len(), 44 + 2 * SOUND.len());
    assert_eq!(&body[..4], b"RIFF");
    assert_eq!(&body[24..28], &16_000_u32.to_le_bytes());
    assert_eq!(&body[44..46], &1_i16.to_le_bytes());
}

// covers: REQ-SETU-022
#[test]
fn key_terms_are_cut_to_the_limit_and_sent_only_to_models_that_take_them() {
    let server = Server::start(|_| reply(200, ANSWER));
    let mut provider = DeepgramProvider::new(settings(&server.address).with_keyterms_max(2));
    assert_eq!(provider.keyterms_max(), 2);
    let list = words(&["main valve", " ", "pump", "gauge", "filter"]);
    provider.hear(&request("en", &list, 5_000)).unwrap();
    assert_eq!(server.seen()[0].values("keyterm"), ["main%20valve", "pump"]);
    let full = DeepgramProvider::new(settings(&server.address));
    assert_eq!(full.keyterms_max(), 100);
    let mut older = DeepgramProvider::new(settings(&server.address).with_model("nova-2").unwrap());
    assert_eq!(older.keyterms_max(), 0);
    older.hear(&request("en", &list, 5_000)).unwrap();
    let seen = &server.seen()[1];
    assert_eq!(seen.values("model"), ["nova-2"]);
    assert!(seen.values("keyterm").is_empty());
}

// covers: REQ-SETU-023
#[test]
fn statuses_say_where_it_went_wrong() {
    let cases = [
        (400, HearFailure::Rejected { status: 400 }),
        (415, HearFailure::Rejected { status: 415 }),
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
        (503, HearFailure::Unavailable),
    ];
    for (status, wanted) in cases {
        let server = Server::start(move |_| reply(status, r#"{"err_msg":"no"}"#));
        let got = provider(&server).hear(&request("en", &[], 5_000));
        assert_eq!(got, Err(wanted), "{status}");
    }
}

// covers: REQ-SETU-024
#[test]
fn a_slow_server_times_out_within_the_budget() {
    let server = Server::start(|_| Reply {
        wait: Duration::from_secs(4),
        ..reply(200, ANSWER)
    });
    let budget_ms = 400;
    let started = Instant::now();
    let got = provider(&server).hear(&request("en", &[], budget_ms));
    assert_eq!(got, Err(HearFailure::TimedOut));
    assert!(started.elapsed() < Duration::from_millis(budget_ms + DEADLINE_SLACK_MS));
}

// covers: REQ-SETU-025
#[test]
fn an_empty_clip_or_a_bad_language_is_refused_with_no_request() {
    let server = Server::start(|_| reply(200, ANSWER));
    let mut provider = provider(&server);
    let empty = Request::new(&[], SampleRate(16_000), "en", DurationMs(5_000));
    assert_eq!(provider.hear(&empty), Err(HearFailure::EmptyClip));
    assert_eq!(
        provider.hear(&request("en&x=1", &[], 5_000)),
        Err(HearFailure::Refused)
    );
    assert_eq!(
        provider.hear(&request("", &[], 5_000)),
        Err(HearFailure::Refused)
    );
    thread::sleep(Duration::from_millis(50));
    assert!(server.seen().is_empty());
}

// covers: REQ-SETU-026
#[test]
fn an_answer_that_is_not_one_is_broken() {
    let too_big = format!("{{\"pad\":\"{}\"}}", " ".repeat(4_096));
    let bodies = [
        "not json".to_owned(),
        r#"{"results":{"channels":[]}}"#.to_owned(),
        r#"{"results":{"channels":[{"alternatives":[{"confidence":0.5}]}]}}"#.to_owned(),
        too_big,
    ];
    for body in bodies {
        let shown = body.chars().take(40).collect::<String>();
        let server = Server::start(move |_| reply(200, &body));
        let settings = settings(&server.address)
            .with_answer_bytes_max(1_024)
            .unwrap();
        let got = DeepgramProvider::new(settings).hear(&request("en", &[], 5_000));
        assert_eq!(got, Err(HearFailure::Broken), "{shown}");
    }
}

// covers: REQ-SETU-027
#[test]
fn a_server_out_of_reach_is_unavailable_and_the_next_clip_is_heard() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = format!("http://{}/v1/listen", listener.local_addr().unwrap());
    drop(listener);
    let got = DeepgramProvider::new(settings(&nobody)).hear(&request("en", &[], 5_000));
    assert_eq!(got, Err(HearFailure::Unavailable));
    let server = Server::start(|seen| {
        if seen.values("language") == ["de"] {
            reply(500, "{}")
        } else {
            reply(200, ANSWER)
        }
    });
    let mut provider = provider(&server);
    assert_eq!(
        provider.hear(&request("de", &[], 5_000)),
        Err(HearFailure::Unavailable)
    );
    assert!(provider.hear(&request("en", &[], 5_000)).is_ok());
}

// covers: REQ-SETU-028
#[test]
fn no_key_word_or_text_is_shown_and_the_name_can_be_set() {
    let server = Server::start(|_| reply(200, ANSWER));
    let mut provider = provider(&server);
    assert_eq!(provider.name(), "deepgram");
    let list = words(&["gauge"]);
    let heard = provider.hear(&request("en", &list, 5_000)).unwrap();
    let shown = format!("{provider:?}");
    for secret in ["test-key", "gauge", heard.text.as_str()] {
        assert!(!shown.contains(secret), "{secret}");
    }
    let failure = HearFailure::Broken.to_string();
    assert!(!failure.contains("valve"));
    let named = DeepgramProvider::new(settings(&server.address).with_name("deepgram-b").unwrap());
    assert_eq!(named.name(), "deepgram-b");
}

// covers: REQ-SETU-029
#[test]
fn settings_that_cannot_be_sent_are_refused() {
    let key = || Secret::new("test-key".to_owned()).unwrap();
    let plain = DeepgramSettings::new(key()).with_address("http://speech.example/v1/listen");
    assert_eq!(plain, Err(HttpSetupError::PlainHttp));
    let query = DeepgramSettings::new(key()).with_address("https://speech.example/v1?x=1");
    assert_eq!(query, Err(HttpSetupError::BadAddress));
    assert_eq!(
        DeepgramSettings::new(key()).with_model(""),
        Err(HttpSetupError::BadModel)
    );
    assert_eq!(
        DeepgramSettings::new(key()).with_name(""),
        Err(HttpSetupError::BadField)
    );
    let zero = DeepgramSettings::new(key()).with_connect_timeout_ms(0);
    assert_eq!(zero, Err(HttpSetupError::BadLimit));
    assert_eq!(
        Secret::new(String::new()).err(),
        Some(HttpSetupError::BadKey)
    );
}

// covers: REQ-SPEAKERS-003
#[test]
fn diarization_is_asked_for_only_when_set_and_its_speakers_pass_through() {
    const SPOKEN: &str = r#"{"results":{"channels":[{"alternatives":[{
      "transcript":"Open the valve","confidence":0.98,"words":[
      {"word":"open","start":0.08,"end":0.4,"speaker":0,"speaker_confidence":0.91},
      {"word":"the","start":0.4,"end":0.52,"speaker":1,"speaker_confidence":0.7},
      {"word":"valve","start":0.52,"end":1.1,"speaker":1,"speaker_confidence":0.65}]}]}]}}"#;
    let server = Server::start(|_| reply(200, SPOKEN));
    let mut plain = provider(&server);
    assert_eq!(plain.settings().diarize_model(), None);
    let unasked = plain.hear_diarized(&request("en", &[], 5_000), 7).unwrap();
    assert!(unasked.turns.is_empty(), "no turns unless asked");
    assert!(server.seen()[0].values("diarize_model").is_empty());
    assert!(server.seen()[0].values("diarize").is_empty());
    let asked = settings(&server.address)
        .with_diarize_model("latest")
        .unwrap();
    let heard = DeepgramProvider::new(asked)
        .hear_diarized(&request("en", &[], 5_000), 7)
        .unwrap();
    assert_eq!(server.seen()[1].values("diarize_model"), ["latest"]);
    assert!(
        server.seen()[1].values("diarize").is_empty(),
        "never the deprecated flag"
    );
    let turns: Vec<(u32, u32, &str, Option<Permille>)> = heard
        .turns
        .iter()
        .map(|turn| {
            (
                turn.from_word,
                turn.to_word,
                turn.label.as_str(),
                turn.confidence,
            )
        })
        .collect();
    assert_eq!(
        turns,
        vec![
            (0, 0, "0", Permille::new(910)),
            (1, 2, "1", Permille::new(650)),
        ]
    );
    assert_eq!(
        settings(&server.address).with_diarize_model("v 2"),
        Err(HttpSetupError::BadModel)
    );
}
