//! Parts the client heard no voice in (a cut with `voiced: false`), through the server as the
//! binary runs it. Silence is no phrase: it ends as `notHeard` with the reason `unvoiced` and its
//! range, for the session (whose client then lets the part's rows go) and in the committer's
//! pull. Words a recogniser writes for such a part anyway come as a phrase with
//! `fromUnvoiced: true`. A profile with `hearUnvoiced = "skip"` asks no recogniser about them.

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

use harness::net::{Http, Target, Version, text};
use serde_json::{Value, json};

const DESK: &str = "token-of-the-test-desk";
const ADMIN: &str = "token-of-the-test-admin";

const FILE: &str = r#"
[server]
listen = [{ address = "127.0.0.1:0" }]
shutdown_seconds = 1

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker"]

[admin]
listen = "127.0.0.1:0"
allowed_from = ["127.0.0.1"]
token_env = "ADMIN_TOKEN"

[recognisers.asked]
kind = "scripted"
texts = ["valve two is closed", "", "a line from nowhere"]

[recognisers.skipping]
kind = "scripted"
texts = ["first words", "second words"]

[profiles.notes.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"], words = ["turbine", "flange"] }]
recognisers = [{ name = "asked" }]
layout = { fields = [{ id = "notes" }] }
keepsSound = true
liveWords = false
placement = false

[profiles.quiet.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "skipping" }]
layout = { fields = [{ id = "notes" }] }
keepsSound = true
liveWords = false
placement = false
hearUnvoiced = "skip"
"#;

fn keys(name: &str) -> Option<String> {
    match name {
        "DESK_TOKEN" => Some(DESK.to_owned()),
        "ADMIN_TOKEN" => Some(ADMIN.to_owned()),
        _ => None,
    }
}

fn target(address: SocketAddr) -> Target {
    Target {
        address,
        version: Version::One,
        tls: false,
    }
}

/// One second of speech-like sound, or of silence.
fn second(voiced: bool) -> Vec<i16> {
    if !voiced {
        return vec![0; 16_000];
    }
    (0..16_000_i32)
        .map(|i| i16::try_from((i * 31) % 4_000 - 2_000).unwrap())
        .collect()
}

/// A binary sound message: ask, part, part start, offset, then the samples.
fn sound_message(ask: u64, part: u32, samples: &[i16]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&ask.to_le_bytes());
    bytes.extend_from_slice(&part.to_le_bytes());
    bytes.extend_from_slice(&(u64::from(part) * 16_000).to_le_bytes());
    bytes.extend_from_slice(&0_u64.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// An HTTP session on the main listener.
struct Speaker {
    http: Http,
    session: String,
    dictation: String,
    ask: u64,
}

impl Speaker {
    async fn open(address: SocketAddr, profile: &str) -> Speaker {
        let mut http = Http::new(target(address)).await;
        let hello = json!({ "kind": "open", "profile": profile, "role": "speaker" });
        let hello = hello.to_string().into_bytes();
        let opened = http.send("POST", "/v1/sessions", DESK, hello, None).await;
        assert_eq!(opened.status(), 201);
        let value: Value = serde_json::from_str(&text(opened).await).unwrap();
        Speaker {
            http,
            session: value["session"].as_str().unwrap().to_owned(),
            dictation: value["welcome"]["dictationId"].as_str().unwrap().to_owned(),
            ask: 0,
        }
    }

    /// Says a one-second part, then cuts it saying whether a voice was heard in it.
    async fn say(&mut self, part: u32, voiced: bool) {
        self.ask += 1;
        let path = format!("/v1/sessions/{}/sound", self.session);
        let body = sound_message(self.ask, part, &second(voiced));
        let sent = self.http.send("POST", &path, DESK, body, None).await;
        assert_eq!(sent.status(), 200);
        self.ask += 1;
        let path = format!("/v1/sessions/{}/commands", self.session);
        let cut = json!({ "kind": "cut", "part": part, "partStart": u64::from(part) * 16_000,
            "length": 16_000, "voiced": voiced });
        let body = json!({ "kind": "command", "ask": self.ask, "command": cut });
        let answered = self
            .http
            .send("POST", &path, DESK, body.to_string().into_bytes(), None)
            .await;
        assert_eq!(answered.status(), 200, "{}", text(answered).await);
    }

    /// How each part ended for this session (its phrase or `notHeard` event), by part, once
    /// `count` parts have.
    async fn endings(&mut self, count: usize) -> Vec<Value> {
        let mut found = Vec::new();
        let mut after = 0;
        let began = Instant::now();
        while found.len() < count && began.elapsed() < Duration::from_secs(20) {
            let path = format!("/v1/sessions/{}/events?after={after}&wait=1", self.session);
            let polled = self.http.send("GET", &path, DESK, Vec::new(), None).await;
            let value: Value = serde_json::from_str(&text(polled).await).unwrap();
            for message in value["messages"].as_array().unwrap() {
                if let Some(seq) = message["event"]["seq"].as_u64() {
                    after = seq;
                }
                if let Some(ending) = ending(&message["event"]) {
                    found.push(ending);
                }
            }
        }
        assert_eq!(found.len(), count, "every part ended: {found:?}");
        found.sort_by_key(|ending| ending[0].as_u64());
        found
    }
}

/// A part's ending in short: `[part, kind, text or reason, fromUnvoiced or start, length]`.
fn ending(event: &Value) -> Option<Value> {
    match event["kind"].as_str() {
        Some("phrase") => {
            let phrase = &event["phrase"];
            Some(json!([
                phrase["part"],
                "phrase",
                phrase["text"],
                phrase.get("fromUnvoiced"),
                phrase["length"]
            ]))
        }
        Some("notHeard") => {
            let ended = &event["notHeard"];
            Some(json!([
                ended["part"],
                "notHeard",
                ended["reason"],
                ended["start"],
                ended["length"]
            ]))
        }
        _ => None,
    }
}

/// The committer's endings of a dictation, by part.
async fn committed(admin: SocketAddr, dictation: &str) -> Vec<Value> {
    let mut http = Http::new(target(admin)).await;
    let pulled = http
        .send("GET", "/v1/admin/commits?max=1000", ADMIN, Vec::new(), None)
        .await;
    assert_eq!(pulled.status(), 200);
    let value: Value = serde_json::from_str(&text(pulled).await).unwrap();
    let mut found: Vec<Value> = value["commits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|commit| commit["dictationId"] == dictation)
        .filter_map(|commit| ending(&commit["event"]))
        .collect();
    found.sort_by_key(|ending| ending[0].as_u64());
    found
}

// covers: REQ-SERVE-057
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn silence_ends_as_not_heard_unvoiced_and_words_for_it_are_marked() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);

    // Asked (the default): the silent part's empty answer is silence, with its range; words
    // written for a silent part are kept and marked.
    let mut asked = Speaker::open(main, "notes").await;
    for (part, voiced) in [(0, true), (1, false), (2, false)] {
        asked.say(part, voiced).await;
    }
    let expected = vec![
        json!([0, "phrase", "valve two is closed", null, 16_000]),
        json!([1, "notHeard", "unvoiced", 16_000, 16_000]),
        json!([2, "phrase", "a line from nowhere", true, 16_000]),
    ];
    assert_eq!(asked.endings(3).await, expected, "the session");
    assert_eq!(
        committed(admin, &asked.dictation).await,
        expected,
        "the committer's pull"
    );

    // Skipped: no recogniser is asked about the silent part, so the next voiced part gets the
    // script's next line.
    let mut quiet = Speaker::open(main, "quiet").await;
    for (part, voiced) in [(0, true), (1, false), (2, true)] {
        quiet.say(part, voiced).await;
    }
    let expected = vec![
        json!([0, "phrase", "first words", null, 16_000]),
        json!([1, "notHeard", "unvoiced", 16_000, 16_000]),
        json!([2, "phrase", "second words", null, 16_000]),
    ];
    assert_eq!(quiet.endings(3).await, expected, "nobody asked");
    started.shutdown().await;
}

// covers: REQ-SERVE-057
#[test]
fn a_bad_hear_unvoiced_is_refused_by_name() {
    let file = FILE.replace("hearUnvoiced = \"skip\"", "hearUnvoiced = \"never\"");
    let problems = shruti_serve::config::check(&file, &keys).err().unwrap();
    let shown = format!("{problems:?}");
    assert!(
        shown.contains("profiles.quiet.settings.hearUnvoiced"),
        "{shown}"
    );
}
