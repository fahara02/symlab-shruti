//! A phrase's sound identity through the server as the binary runs it: every heard part's phrase
//! carries `soundSha256`, the digest of its samples, equal for the same samples in another
//! dictation (a part sent again after a re-home); a cut's `rehomedFrom` comes back in its phrase,
//! a bad one is refused by name; the committer's pull carries both.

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
use shruti_serve::marks::sound_sha256;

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

[recognisers.stand-in]
kind = "scripted"
text = "valve two is closed"

[profiles.notes.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "stand-in" }]
layout = { fields = [{ id = "notes" }] }
keepsSound = true
liveWords = false
placement = false
"#;

fn keys(name: &str) -> Option<String> {
    match name {
        "DESK_TOKEN" => Some(DESK.to_owned()),
        "ADMIN_TOKEN" => Some(ADMIN.to_owned()),
        _ => None,
    }
}

/// One second of sound of its own for each seed.
fn samples(seed: i32) -> Vec<i16> {
    (0..16_000_i32)
        .map(|i| i16::try_from((i * 31 + seed * 7_919) % 4_000 - 2_000).unwrap())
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

/// A cut of a one-second part, with what else it says.
fn cut_message(ask: u64, part: u32, extra: &Value) -> Vec<u8> {
    let mut command = json!({ "kind": "cut", "part": part, "partStart": u64::from(part) * 16_000,
        "length": 16_000, "voiced": true });
    for (key, value) in extra.as_object().unwrap() {
        command[key] = value.clone();
    }
    json!({ "kind": "command", "ask": ask, "command": command })
        .to_string()
        .into_bytes()
}

/// An HTTP session on the main listener: its id and its dictation's.
struct Speaker {
    http: Http,
    session: String,
    dictation: String,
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
            dictation: value["welcome"]["dictationId"].as_str().unwrap().to_owned(),
            ask: 0,
        }
    }

    /// Says a part: its sound, then its cut with `extra`; the cut's status and answer.
    async fn say(&mut self, part: u32, sound: &[i16], extra: &Value) -> (u16, Value) {
        self.ask += 1;
        let path = format!("/v1/sessions/{}/sound", self.session);
        let body = sound_message(self.ask, part, sound);
        let sent = self.http.send("POST", &path, DESK, body, None).await;
        assert_eq!(sent.status(), 200);
        self.ask += 1;
        let path = format!("/v1/sessions/{}/commands", self.session);
        let body = cut_message(self.ask, part, extra);
        let answered = self.http.send("POST", &path, DESK, body, None).await;
        let status = answered.status().as_u16();
        (status, serde_json::from_str(&text(answered).await).unwrap())
    }

    /// The phrase events of this session, by part, once there are `count` of them.
    async fn phrases(&mut self, count: usize) -> Vec<Value> {
        let mut phrases = Vec::new();
        let mut after = 0;
        let began = Instant::now();
        while phrases.len() < count && began.elapsed() < Duration::from_secs(20) {
            let path = format!("/v1/sessions/{}/events?after={after}&wait=1", self.session);
            let polled = self.http.send("GET", &path, DESK, Vec::new(), None).await;
            let value: Value = serde_json::from_str(&text(polled).await).unwrap();
            for message in value["messages"].as_array().unwrap() {
                if let Some(seq) = message["event"]["seq"].as_u64() {
                    after = seq;
                }
                if message["event"]["kind"] == "phrase" {
                    phrases.push(message["event"]["phrase"].clone());
                }
            }
        }
        assert_eq!(phrases.len(), count, "every part heard");
        phrases.sort_by_key(|phrase| phrase["part"].as_u64());
        phrases
    }
}

/// The committer's phrases, by dictation and part.
async fn committed(admin: SocketAddr) -> Vec<(String, Value)> {
    let target = Target {
        address: admin,
        version: Version::One,
        tls: false,
    };
    let mut http = Http::new(target).await;
    let pulled = http
        .send("GET", "/v1/admin/commits?max=1000", ADMIN, Vec::new(), None)
        .await;
    assert_eq!(pulled.status(), 200);
    let value: Value = serde_json::from_str(&text(pulled).await).unwrap();
    value["commits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|commit| commit["event"]["kind"] == "phrase")
        .map(|commit| {
            let dictation = commit["dictationId"].as_str().unwrap().to_owned();
            (dictation, commit["event"]["phrase"].clone())
        })
        .collect()
}

// covers: REQ-SERVE-050, REQ-SERVE-051, REQ-SERVE-052
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_sent_again_after_a_re_home_has_the_same_digest_and_says_where_it_came_from() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);
    let (first, second, third) = (samples(1), samples(2), samples(3));

    // The old dictation hears parts 0 and 1; its phrases are lost to the client.
    let mut old = Speaker::open(main).await;
    assert_eq!(old.say(0, &first, &json!({})).await.0, 200);
    assert_eq!(
        old.say(1, &second, &json!({ "label": "guest-1" })).await.0,
        200
    );
    let old_phrases = old.phrases(2).await;

    // The client re-homes: its part 1 is part 0 of the new dictation, sent again.
    let mut new = Speaker::open(main).await;
    let from = json!({ "dictationId": old.dictation, "part": 1 });
    let bad = json!({ "rehomedFrom": { "dictationId": "two words", "part": 1 } });
    let (status, answer) = new.say(0, &second, &bad).await;
    assert_eq!(status, 400, "{answer}");
    assert_eq!(answer["path"], "message.command.rehomedFrom.dictationId");
    let bad = json!({ "rehomedFrom": { "dictationId": old.dictation, "part": -1 } });
    assert_eq!(
        new.say(0, &second, &bad).await.1["path"],
        "message.command.rehomedFrom.part"
    );
    let moved = json!({ "rehomedFrom": from, "saidAtMs": 1_798_000 });
    assert_eq!(new.say(0, &second, &moved).await.0, 200);
    assert_eq!(new.say(1, &third, &json!({})).await.0, 200);
    let new_phrases = new.phrases(2).await;

    let digests = [&first, &second].map(|sound| json!(sound_sha256(sound)));
    for (phrase, digest) in old_phrases.iter().zip(&digests) {
        assert_eq!(&phrase["soundSha256"], digest, "every heard part: {phrase}");
        assert!(phrase.get("rehomedFrom").is_none());
    }
    assert_eq!(old_phrases[1]["label"], "guest-1");
    assert_eq!(
        new_phrases[0]["soundSha256"], old_phrases[1]["soundSha256"],
        "the same samples in another dictation"
    );
    assert_eq!(new_phrases[0]["rehomedFrom"], from);
    assert_eq!(new_phrases[0]["saidAtMs"], 1_798_000);
    assert_eq!(new_phrases[1]["soundSha256"], json!(sound_sha256(&third)));
    assert!(
        new_phrases[1].get("rehomedFrom").is_none(),
        "a part not moved"
    );

    // The committer's pull carries the same phrase JSON.
    let commits = committed(admin).await;
    let of = |dictation: &str, part: u64| {
        commits
            .iter()
            .find(|(id, phrase)| id == dictation && phrase["part"] == part)
            .map(|(_id, phrase)| phrase.clone())
            .unwrap()
    };
    let pairs = [
        (of(&old.dictation, 0), &old_phrases[0]),
        (of(&old.dictation, 1), &old_phrases[1]),
        (of(&new.dictation, 0), &new_phrases[0]),
        (of(&new.dictation, 1), &new_phrases[1]),
    ];
    for (pulled, seen) in pairs {
        for key in ["soundSha256", "rehomedFrom", "label", "saidAtMs"] {
            assert_eq!(pulled.get(key), seen.get(key), "{key} of {seen}");
        }
    }
    started.shutdown().await;
}
