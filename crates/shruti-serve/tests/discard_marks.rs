//! A discarded part fully accounted for, through the server as the binary runs it: a `discard`
//! may say `partStart`, `length` and `why`; they come back on the part's `discarded` event and in
//! the committer's pull, bad ones are refused by name, and a bare discard of an older client still
//! works.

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

fn target(address: SocketAddr) -> Target {
    Target {
        address,
        version: Version::One,
        tls: false,
    }
}

/// An HTTP session on the main listener.
struct Speaker {
    http: Http,
    session: String,
    dictation: String,
    ask: u64,
}

impl Speaker {
    async fn open(address: SocketAddr) -> Speaker {
        let mut http = Http::new(target(address)).await;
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

    /// Sends a command; its status and answer.
    async fn command(&mut self, command: Value) -> (u16, Value) {
        self.ask += 1;
        let path = format!("/v1/sessions/{}/commands", self.session);
        let body = json!({ "kind": "command", "ask": self.ask, "command": command });
        let answered = self
            .http
            .send("POST", &path, DESK, body.to_string().into_bytes(), None)
            .await;
        let status = answered.status().as_u16();
        (status, serde_json::from_str(&text(answered).await).unwrap())
    }

    /// The `discarded` events of this session, by part, once there are `count` of them.
    async fn discarded(&mut self, count: usize) -> Vec<Value> {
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
                if message["event"]["kind"] == "discarded" {
                    found.push(message["event"].clone());
                }
            }
        }
        assert_eq!(found.len(), count, "every part discarded");
        found.sort_by_key(|event| event["part"].as_u64());
        found
    }
}

/// The committer's `discarded` events of a dictation, by part.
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
        .filter(|commit| commit["event"]["kind"] == "discarded")
        .map(|commit| commit["event"].clone())
        .collect();
    found.sort_by_key(|event| event["part"].as_u64());
    found
}

// covers: REQ-SERVE-056
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_discarded_part_carries_its_range_and_why_to_the_client_and_the_committer() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);
    let mut speaker = Speaker::open(main).await;

    let refused = [
        (json!({ "why": "noise" }), "message.command.why"),
        (json!({ "length": 0 }), "message.command.length"),
        (json!({ "length": -1 }), "message.command.length"),
        (json!({ "partStart": 1.5 }), "message.command.partStart"),
        (
            json!({ "partStart": u64::MAX, "length": 2 }),
            "message.command.length",
        ),
    ];
    for (extra, path) in refused {
        let mut command = json!({ "kind": "discard", "part": 0 });
        for (key, value) in extra.as_object().unwrap() {
            command[key] = value.clone();
        }
        let (status, answer) = speaker.command(command).await;
        assert_eq!(status, 400, "{extra}: {answer}");
        assert_eq!(answer["path"], path, "{extra}");
    }

    let silent = json!({ "kind": "discard", "part": 0, "partStart": 0, "length": 24_000,
        "why": "silent" });
    let short = json!({ "kind": "discard", "part": 1, "partStart": 24_000, "length": 2_000,
        "why": "short" });
    let bare = json!({ "kind": "discard", "part": 2 });
    for command in [silent, short, bare] {
        let (status, answer) = speaker.command(command).await;
        assert_eq!(status, 200, "{answer}");
    }
    let seen = speaker.discarded(3).await;
    let ranges = |events: &[Value]| -> Vec<Value> {
        events
            .iter()
            .map(|event| {
                json!([
                    event["part"],
                    event.get("partStart"),
                    event.get("length"),
                    event.get("why")
                ])
            })
            .collect()
    };
    let expected = vec![
        json!([0, 0, 24_000, "silent"]),
        json!([1, 24_000, 2_000, "short"]),
        json!([2, null, null, null]),
    ];
    assert_eq!(
        ranges(&seen),
        expected,
        "an older client's bare discard says none"
    );

    let pulled = committed(admin, &speaker.dictation).await;
    assert_eq!(
        ranges(&pulled),
        expected,
        "the committer's pull says the same"
    );
    started.shutdown().await;
}
