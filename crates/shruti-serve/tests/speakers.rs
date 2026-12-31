//! Speakers through the server as the binary runs it, with `[kantha]` on (cargo feature
//! `kantha`): a recogniser that gives each word's speaker and a host label on one part's cut
//! become a `speakers` message after each phrase, the label winning over the recogniser's
//! labels and naming the speaker; and a sidecar that is missing never holds a phrase back.

#![cfg(feature = "kantha")]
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
use std::time::{Duration, Instant};

use base64::Engine as _;
use harness::net::{Http, Target, Version, text};
use serde_json::{Value, json};

const DESK: &str = "token-of-the-test-desk";

/// Four words, two by one speaker and two by another, as the recogniser labels them.
const HEARD: &str = r#"{"text":"one two three four","words":[
    {"text":"one","start":0.0,"end":0.25,"speaker":"spk_0"},
    {"text":"two","start":0.25,"end":0.5,"speaker":"spk_0"},
    {"text":"three","start":0.5,"end":0.75,"speaker":"spk_1"},
    {"text":"four","start":0.75,"end":1.0,"speaker":"spk_1"}]}"#;

fn config(url: &str) -> String {
    format!(
        r#"
[server]
listen = [{{ address = "127.0.0.1:0" }}]
shutdown_seconds = 1

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker"]

[kantha]
command = "/no/such/kantha-sidecar"
budget_ms = 30000

[recognisers.cloud]
kind = "http-json"
url = "{url}"
allow_plain_http = true
answer = {{ text = "text", words = "words", word_start = "start", word_end = "end",
           word_speaker = "speaker" }}

[profiles.notes.settings]
language = "en"
languages = [{{ code = "en", scripts = ["latin"] }}]
recognisers = [{{ name = "cloud" }}]
layout = {{ fields = [{{ id = "notes" }}] }}
keepsSound = true
liveWords = false
placement = false
"#
    )
}

fn keys(name: &str) -> Option<String> {
    (name == "DESK_TOKEN").then(|| DESK.to_owned())
}

/// A recogniser over HTTP that hears [`HEARD`] in every part.
async fn recogniser() -> String {
    let hear = axum::routing::post(|| async {
        let kind = [(axum::http::header::CONTENT_TYPE, "application/json")];
        (kind, HEARD)
    });
    let router = axum::Router::new().route("/hear", hear);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    format!("http://{address}/hear")
}

/// An HTTP session on the main listener.
struct Speaker {
    http: Http,
    session: String,
    ask: u64,
}

impl Speaker {
    async fn open(address: SocketAddr) -> Speaker {
        let target = Target {
            address,
            version: Version::One,
            tls: false,
        };
        let mut http = Http::new(target).await;
        let hello = br#"{"kind":"open","profile":"notes","role":"speaker"}"#.to_vec();
        let opened = http.send("POST", "/v1/sessions", DESK, hello, None).await;
        assert_eq!(opened.status(), 201);
        let value: Value = serde_json::from_str(&text(opened).await).unwrap();
        Speaker {
            http,
            session: value["session"].as_str().unwrap().to_owned(),
            ask: 0,
        }
    }

    async fn command(&mut self, command: Value) {
        self.ask += 1;
        let path = format!("/v1/sessions/{}/commands", self.session);
        let body = json!({ "kind": "command", "ask": self.ask, "command": command });
        let answered = self
            .http
            .send("POST", &path, DESK, body.to_string().into_bytes(), None)
            .await;
        let status = answered.status().as_u16();
        assert_eq!(status, 200, "{}", text(answered).await);
    }

    /// Says one second of voiced sound as `part`, cut with `label`.
    async fn say(&mut self, part: u32, label: Option<&str>) {
        let start = u64::from(part) * 16_000;
        let samples: Vec<u8> = (0..16_000_i32)
            .flat_map(|n| i16::try_from((n % 40 - 20) * 400).unwrap().to_le_bytes())
            .collect();
        let pcm = base64::engine::general_purpose::STANDARD.encode(samples);
        self.command(
            json!({ "kind": "sound", "part": part, "partStart": start, "offset": 0,
            "pcm16le": pcm }),
        )
        .await;
        let mut cut = json!({ "kind": "cut", "part": part, "partStart": start, "length": 16_000 });
        if let Some(label) = label {
            cut["label"] = json!(label);
        }
        self.command(cut).await;
    }

    /// Every message until `speakers` messages for `parts` parts came, in order.
    async fn until_speakers(&mut self, parts: usize) -> Vec<Value> {
        let mut seen = Vec::new();
        let began = Instant::now();
        let count = |seen: &[Value]| seen.iter().filter(|m| m["kind"] == "speakers").count();
        while count(&seen) < parts && began.elapsed() < Duration::from_secs(20) {
            let path = format!("/v1/sessions/{}/events?wait=1", self.session);
            let polled = self.http.send("GET", &path, DESK, Vec::new(), None).await;
            let value: Value = serde_json::from_str(&text(polled).await).unwrap();
            seen.extend(value["messages"].as_array().unwrap().iter().cloned());
        }
        seen
    }
}

/// The runs of a `speakers` message: `(fromWord, toWord, speaker)`.
fn runs(message: &Value) -> Vec<(u64, u64, u64)> {
    message["speakers"]["turns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|turn| {
            let at = |key: &str| turn[key].as_u64().unwrap();
            (at("fromWord"), at("toWord"), at("speaker"))
        })
        .collect()
}

// covers: REQ-SPEAKERS-007, REQ-SPEAKERS-008
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn labels_and_recogniser_turns_become_speakers_after_each_phrase_without_a_sidecar() {
    let plan = shruti_serve::config::check(&config(&recogniser().await), &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let mut speaker = Speaker::open(started.addresses[0]).await;
    let began = Instant::now();
    speaker.say(0, Some("interviewer")).await;
    speaker.say(1, None).await;
    let seen = speaker.until_speakers(2).await;
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "a missing sidecar holds nothing back, though its budget is 30 s"
    );
    let phrase_at = |part: u64| {
        seen.iter()
            .position(|m| m["event"]["kind"] == "phrase" && m["event"]["phrase"]["part"] == part)
            .unwrap()
    };
    let speakers_at = |part: u64| {
        seen.iter()
            .position(|m| m["kind"] == "speakers" && m["speakers"]["part"] == part)
            .unwrap()
    };
    assert!(
        speakers_at(0) > phrase_at(0),
        "after the phrase it is about"
    );
    assert!(speakers_at(1) > phrase_at(1));
    let first = &seen[speakers_at(0)];
    assert_eq!(first["speakers"]["speaker"], 1);
    assert_eq!(
        runs(first),
        vec![(0, 3, 1)],
        "the label wins over the recogniser's"
    );
    assert_eq!(
        first["speakers"]["people"],
        json!([{ "speaker": 1, "role": "interviewer", "enrolled": null }])
    );
    let second = &seen[speakers_at(1)];
    assert_eq!(
        runs(second),
        vec![(0, 1, 2), (2, 3, 3)],
        "the recogniser's own turns"
    );
    assert_eq!(
        second["speakers"]["speaker"], 2,
        "a tie goes to the lower number"
    );
    assert!(
        seen.iter()
            .filter(|m| m["kind"] == "speakers")
            .all(|m| m.get("seq").is_none()),
        "not numbered"
    );
    started.shutdown().await;
}
