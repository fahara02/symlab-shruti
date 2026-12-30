//! Parts a client lost on its device (`lostOnDevice`) through the server as the binary runs it:
//! the speaker's report is answered by the hub itself over WebSocket and HTTP, a bad one is
//! refused by name, a session that is not the speaker is not allowed, and the committer's pull
//! gives every report once.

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

use futures_util::{SinkExt as _, StreamExt as _};
use harness::net::{Http, Target, Version, text};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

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
roles = ["speaker", "viewer"]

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

fn report(ask: u64, part: u32, last: u32, why: &str) -> Value {
    let command = json!({ "kind": "lostOnDevice", "part": part, "last": last, "why": why,
        "bytes": 4_096 });
    json!({ "kind": "command", "ask": ask, "command": command })
}

/// Posts a JSON body; its status and answer.
async fn post(http: &mut Http, path: &str, bearer: &str, body: &Value) -> (u16, Value) {
    let sent = http
        .send("POST", path, bearer, body.to_string().into_bytes(), None)
        .await;
    let status = sent.status().as_u16();
    let answer = text(sent).await;
    (status, serde_json::from_str(&answer).unwrap_or(Value::Null))
}

/// The committer's `lostOnDevice` items of one pull.
async fn pulled(admin: SocketAddr) -> Vec<Value> {
    let mut http = Http::new(target(admin)).await;
    let pulled = http
        .send("GET", "/v1/admin/commits?max=1000", ADMIN, Vec::new(), None)
        .await;
    assert_eq!(pulled.status(), 200);
    let value: Value = serde_json::from_str(&text(pulled).await).unwrap();
    value["commits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|commit| commit["kind"] == "lostOnDevice")
        .cloned()
        .collect()
}

// covers: REQ-SERVE-055
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parts_lost_on_a_device_are_answered_by_the_hub_and_pulled_once_by_the_committer() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);

    // Over HTTP: the speaker's report is taken; a bad one is named.
    let mut http = Http::new(target(main)).await;
    let hello = json!({ "kind": "open", "profile": "notes", "role": "speaker" });
    let (status, opened) = post(&mut http, "/v1/sessions", DESK, &hello).await;
    assert_eq!(status, 201, "{opened}");
    let session = opened["session"].as_str().unwrap().to_owned();
    let dictation = opened["welcome"]["dictationId"]
        .as_str()
        .unwrap()
        .to_owned();
    let commands = format!("/v1/sessions/{session}/commands");
    let (status, answer) = post(&mut http, &commands, DESK, &report(1, 0, 2, "keyLost")).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer,
        json!({ "kind": "answer", "ask": 1, "answer": { "kind": "taken" } })
    );
    let (status, answer) = post(&mut http, &commands, DESK, &report(2, 3, 1, "keyLost")).await;
    assert_eq!(status, 400);
    assert_eq!(answer["path"], "message.command.last");
    let (status, answer) = post(&mut http, &commands, DESK, &report(3, 0, 0, "whatever")).await;
    assert_eq!(status, 400);
    assert_eq!(answer["path"], "message.command.why");

    // A viewer of the same dictation may not report.
    let hello =
        json!({ "kind": "attach", "dictationId": dictation, "role": "viewer", "receivedSeq": 0 });
    let (status, viewing) = post(&mut http, "/v1/sessions", DESK, &hello).await;
    assert_eq!(status, 201, "{viewing}");
    let viewer = viewing["session"].as_str().unwrap().to_owned();
    let path = format!("/v1/sessions/{viewer}/commands");
    let (status, answer) = post(&mut http, &path, DESK, &report(1, 5, 5, "keyLost")).await;
    assert_eq!(status, 200);
    assert_eq!(answer, json!({ "kind": "notAllowed", "ask": 1 }));

    // Over WebSocket: the answer comes in the stream, after what was queued.
    let (mut socket, _keep) = harness::ws::socket(target(main), DESK).await;
    let hello = json!({ "kind": "open", "profile": "notes", "role": "speaker" });
    socket.send(Message::text(hello.to_string())).await.unwrap();
    let report_text = report(9, 4, 7, "evicted").to_string();
    socket.send(Message::text(report_text)).await.unwrap();
    let began = Instant::now();
    let mut ws_dictation = None;
    let mut answer = None;
    while answer.is_none() && began.elapsed() < Duration::from_secs(10) {
        let Ok(Some(Ok(Message::Text(frame)))) =
            tokio::time::timeout(Duration::from_secs(5), socket.next()).await
        else {
            continue;
        };
        let value: Value = serde_json::from_str(frame.as_str()).unwrap();
        if value["kind"] == "welcome" {
            ws_dictation = value["dictationId"].as_str().map(str::to_owned);
        }
        if value["kind"] == "answer" && value["ask"] == 9 {
            answer = Some(value);
        }
    }
    assert_eq!(answer.unwrap()["answer"], json!({ "kind": "taken" }));
    let ws_dictation = ws_dictation.unwrap();

    // The committer's pull gives each report once, with its dictation and run of parts.
    let mut lost = pulled(admin).await;
    lost.sort_by_key(|item| item["part"].as_u64());
    let seen: Vec<(String, u64, u64, String, u64)> = lost
        .iter()
        .map(|item| {
            (
                item["dictationId"].as_str().unwrap().to_owned(),
                item["part"].as_u64().unwrap(),
                item["last"].as_u64().unwrap(),
                item["why"].as_str().unwrap().to_owned(),
                item["bytes"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            (dictation, 0, 2, "keyLost".to_owned(), 4_096),
            (ws_dictation, 4, 7, "evicted".to_owned(), 4_096),
        ]
    );
    assert!(pulled(admin).await.is_empty(), "each report once");
}
