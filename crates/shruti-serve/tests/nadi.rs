//! Nadi through the server as the binary runs it: a hello's `traceparent` becomes the hub's span
//! in the committer's pull; a speaker's `stats` are answered by the hub (once per `seq`), moved
//! into the metrics with the site label and pulled once as `deviceStats`; the committer's
//! duplicates report raises a P7 alert; the committer's ack times P3.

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
use shruti_serve::nadi::trace::TraceParent;
use tokio_tungstenite::tungstenite::Message;

const DESK: &str = "token-of-the-test-desk";
const ADMIN: &str = "token-of-the-test-admin";
const TRACE: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

const FILE: &str = r#"
[server]
listen = [{ address = "127.0.0.1:0" }]
shutdown_seconds = 1

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker", "viewer", "metrics"]

[admin]
listen = "127.0.0.1:0"
allowed_from = ["127.0.0.1"]
token_env = "ADMIN_TOKEN"

[nadi]
site = "test-site"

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

fn command(ask: u64, command: Value) -> Value {
    json!({ "kind": "command", "ask": ask, "command": command })
}

fn stats(ask: u64, seq: u64) -> Value {
    command(
        ask,
        json!({ "kind": "stats", "seq": seq, "clickToFirstFrameMs": 180, "keptParts": 1,
            "keptBytes": 32_000, "quota": "ok", "longTasks": 2, "longTaskMaxMs": 90,
            "discarded": { "short": 1 }, "resumedMs": [700] }),
    )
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

/// One committer's pull.
async fn pulled(admin: SocketAddr) -> Vec<Value> {
    let mut http = Http::new(target(admin)).await;
    let pulled = http
        .send("GET", "/v1/admin/commits?max=1000", ADMIN, Vec::new(), None)
        .await;
    assert_eq!(pulled.status(), 200);
    let value: Value = serde_json::from_str(&text(pulled).await).unwrap();
    value["commits"].as_array().unwrap().clone()
}

/// The metrics text.
async fn metrics(main: SocketAddr) -> String {
    let mut http = Http::new(target(main)).await;
    let answer = http.send("GET", "/metrics", DESK, Vec::new(), None).await;
    assert_eq!(answer.status(), 200);
    text(answer).await
}

// covers: REQ-NADI-001, REQ-NADI-002, REQ-NADI-003, REQ-NADI-011
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn telemetry_goes_through_the_server_to_the_metrics_and_the_committer() {
    let plan = shruti_serve::config::check(FILE, &keys).unwrap();
    let started = shruti_serve::app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);
    let hub_span = TraceParent::parse(TRACE).unwrap().hub_span().header();

    // A speaker over HTTP with a trace: its stats are taken once per seq; a bad one is named.
    let mut http = Http::new(target(main)).await;
    let hello =
        json!({ "kind": "open", "profile": "notes", "role": "speaker", "traceparent": TRACE });
    let (status, opened) = post(&mut http, "/v1/sessions", DESK, &hello).await;
    assert_eq!(status, 201, "{opened}");
    let session = opened["session"].as_str().unwrap().to_owned();
    let dictation = opened["welcome"]["dictationId"]
        .as_str()
        .unwrap()
        .to_owned();
    let commands = format!("/v1/sessions/{session}/commands");
    let (status, answer) = post(&mut http, &commands, DESK, &stats(1, 1)).await;
    assert_eq!(
        (status, &answer["answer"]["kind"]),
        (200, &json!("taken")),
        "{answer}"
    );
    let (_, answer) = post(&mut http, &commands, DESK, &stats(2, 1)).await;
    assert_eq!(answer["answer"]["kind"], "alreadyHad");
    let bad = command(3, json!({ "kind": "stats", "seq": 2, "words": 3 }));
    let (status, answer) = post(&mut http, &commands, DESK, &bad).await;
    assert_eq!(
        (status, answer["path"].as_str()),
        (400, Some("message.command.words"))
    );

    // One part heard.
    let pcm = shruti_serve::json::pcm16le(&vec![900_i16; 16_000]);
    let sound = json!({ "kind": "sound", "part": 0, "partStart": 0, "offset": 0, "pcm16le": pcm });
    let (status, answer) = post(&mut http, &commands, DESK, &command(4, sound)).await;
    assert_eq!(status, 200, "{answer}");
    let cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 16_000, "voiced": true });
    let (status, answer) = post(&mut http, &commands, DESK, &command(5, cut)).await;
    assert_eq!(status, 200, "{answer}");

    // A viewer may not report stats.
    let hello = json!({ "kind": "attach", "dictationId": dictation, "role": "viewer",
        "receivedSeq": 0 });
    let (_, viewing) = post(&mut http, "/v1/sessions", DESK, &hello).await;
    let viewer = viewing["session"].as_str().unwrap().to_owned();
    let path = format!("/v1/sessions/{viewer}/commands");
    let (_, answer) = post(&mut http, &path, DESK, &stats(1, 9)).await;
    assert_eq!(answer, json!({ "kind": "notAllowed", "ask": 1 }));

    // Over WebSocket the speaker's stats are answered in the stream.
    let (mut socket, _keep) = harness::ws::socket(target(main), DESK).await;
    let hello =
        json!({ "kind": "open", "profile": "notes", "role": "speaker", "traceparent": TRACE });
    socket.send(Message::text(hello.to_string())).await.unwrap();
    socket
        .send(Message::text(stats(9, 1).to_string()))
        .await
        .unwrap();
    let began = Instant::now();
    let mut answer = None;
    while answer.is_none() && began.elapsed() < Duration::from_secs(10) {
        let Ok(Some(Ok(Message::Text(frame)))) =
            tokio::time::timeout(Duration::from_secs(5), socket.next()).await
        else {
            continue;
        };
        let value: Value = serde_json::from_str(frame.as_str()).unwrap();
        if value["kind"] == "answer" && value["ask"] == 9 {
            answer = Some(value);
        }
    }
    assert_eq!(answer.unwrap()["answer"], json!({ "kind": "taken" }));

    // The committer reports duplicates: one that passed is a P7 alert.
    let mut admin_http = Http::new(target(admin)).await;
    let report = json!({ "refused": 2, "passed": 1 });
    let (status, _) = post(&mut admin_http, "/v1/admin/duplicates", ADMIN, &report).await;
    assert_eq!(status, 204);
    let (status, _) = post(
        &mut admin_http,
        "/v1/admin/duplicates",
        ADMIN,
        &json!({ "x": 1 }),
    )
    .await;
    assert_eq!(status, 400);

    // The pull: the device's stats once with the hub's span, the alert, the events traced.
    let items = pulled(admin).await;
    let devices: Vec<&Value> = items
        .iter()
        .filter(|item| item["kind"] == "deviceStats")
        .collect();
    assert_eq!(devices.len(), 2, "one per dictation and seq: {items:?}");
    let ours = devices
        .iter()
        .find(|item| item["dictationId"] == dictation.as_str())
        .unwrap();
    assert_eq!(ours["traceparent"], hub_span.as_str());
    assert_eq!(ours["stats"]["keptBytes"], 32_000);
    let alert = items.iter().find(|item| item["kind"] == "alert").unwrap();
    assert_eq!(
        (&alert["budget"], &alert["value"]),
        (&json!("P7"), &json!(1))
    );
    let phrase = items
        .iter()
        .find(|item| item["dictationId"] == dictation.as_str() && item["event"]["kind"] == "phrase")
        .unwrap();
    assert_eq!(phrase["traceparent"], hub_span.as_str());
    let pulled_again = pulled(admin).await;
    assert!(
        pulled_again
            .iter()
            .all(|item| item["kind"] != "deviceStats" && item["kind"] != "alert")
    );

    // The ack of the phrase times P3; the metrics carry the site label.
    let acks = json!({ "acks": [{ "dictationId": dictation, "seq": phrase["seq"] }] });
    let (status, _) = post(&mut admin_http, "/v1/admin/commits/ack", ADMIN, &acks).await;
    assert_eq!(status, 204);
    let text = metrics(main).await;
    for line in [
        "shruti_device_stats_total{site=\"test-site\"} 2",
        "shruti_click_to_first_frame_ms_count{site=\"test-site\"} 2",
        "shruti_back_to_resumed_ms_count{site=\"test-site\",side=\"browser\"} 2",
        "shruti_device_long_tasks_total{site=\"test-site\"} 4",
        "shruti_device_discarded_total{site=\"test-site\",why=\"short\"} 2",
        "shruti_duplicates_passed_total{site=\"test-site\"} 1",
        "shruti_alerts_total{site=\"test-site\",budget=\"P7\"} 1",
        "shruti_frame_handling_us_count{site=\"test-site\"} 1",
        "shruti_part_end_to_saved_ms_count{site=\"test-site\"} 1",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    assert!(!text.contains(&dictation), "no dictation in the metrics");
    assert!(!text.contains("valve"), "no heard word in the metrics");
}
