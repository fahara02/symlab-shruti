//! A graceful drain and a fast resume, through the server as the binary runs it (in process, on
//! files): the admin asks for a drain; `/readyz` says not ready at once while `/healthz` stays
//! ok; a new session or dictation is refused as `draining` on WebSocket, HTTP and the admin
//! listener; every open session (WebSocket, server-sent events, long polling, gRPC) ends with
//! `goAway`; a hearing under way ends and its phrase is journalled. The next start rebuilds every
//! dictation before it listens, quickly; a client attaching with the last event it had gets
//! exactly the events after it, and every part has one phrase, even a part sent again.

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
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use harness::client::{Client, Kind, connect};
use harness::net::{Http, Target, Version, text};
use serde_json::{Value, json};
use shruti_core::{EventKind, Seq, Settings};
use shruti_serve::app::{self, Started};
use shruti_serve::drain::{Drained, GO_AWAY_RETRY_MS};
use shruti_server::contract::fixture::{cut, frame};
use shruti_server::{ClientMessage, DictationId, Hello, Refusal, Role, ServerMessage};
use tokio::sync::mpsc;

const DESK: &str = "token-of-the-test-desk";
const ADMIN: &str = "token-of-the-test-admin";
const HEARD: &str = "valve two is closed";

/// The profile's settings, for the test clients to read the `started` event.
const SETTINGS: &str = r#"{ "language": "en", "languages": [{ "code": "en", "scripts": ["latin"] }],
    "recognisers": [{ "name": "slow" }], "layout": { "fields": [{ "id": "notes" }] },
    "keepsSound": true, "liveWords": false, "placement": false }"#;

fn known() -> Vec<Settings> {
    let value = serde_json::from_str(SETTINGS).unwrap();
    let draft = shruti_json::read_settings(&value, "settings").unwrap();
    vec![Settings::check(&draft).unwrap()]
}

/// The config: tokens, the admin listener, a file journal in `folder`, a recogniser at `url`.
fn config(folder: &Path, url: &str) -> String {
    let folder = folder.to_str().unwrap().replace('\\', "/");
    format!(
        r#"
[server]
listen = [{{ address = "127.0.0.1:0" }}]
shutdown_seconds = 1
drain_grace_seconds = 10

[hub]
dictations_per_principal_max = 100

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker", "editor", "viewer", "metrics"]

[admin]
listen = "127.0.0.1:0"
allowed_from = ["127.0.0.1"]
token_env = "ADMIN_TOKEN"

[journal]
keep = "files"
folder = "{folder}"

[recognisers.slow]
kind = "http-json"
url = "{url}"
allow_plain_http = true
answer = {{ text = "text" }}

[profiles.notes.settings]
language = "en"
languages = [{{ code = "en", scripts = ["latin"] }}]
recognisers = [{{ name = "slow" }}]
layout = {{ fields = [{{ id = "notes" }}] }}
keepsSound = true
liveWords = false
placement = false
"#
    )
}

fn keys(name: &str) -> Option<String> {
    match name {
        "DESK_TOKEN" => Some(DESK.to_owned()),
        "ADMIN_TOKEN" => Some(ADMIN.to_owned()),
        _ => None,
    }
}

/// A fresh folder for a journal.
fn journal_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("shruti-drain-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&folder);
    folder
}

/// A recogniser over HTTP that hears the same words in every part, after `delay_ms`; `calls`
/// counts the requests that reached it.
struct Recogniser {
    url: String,
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicU64>,
}

async fn recogniser() -> Recogniser {
    let delay_ms = Arc::new(AtomicU64::new(0));
    let calls = Arc::new(AtomicU64::new(0));
    let (delay, counted) = (Arc::clone(&delay_ms), Arc::clone(&calls));
    let hear = axum::routing::post(move || {
        let (delay, counted) = (Arc::clone(&delay), Arc::clone(&counted));
        async move {
            counted.fetch_add(1, Ordering::SeqCst);
            let wait = delay.load(Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(wait)).await;
            let kind = [(axum::http::header::CONTENT_TYPE, "application/json")];
            (kind, json!({ "text": HEARD }).to_string())
        }
    });
    let router = axum::Router::new().route("/hear", hear);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });
    Recogniser {
        url: format!("http://{address}/hear"),
        delay_ms,
        calls,
    }
}

/// A started server and the task that drains it when asked.
struct Server {
    main: SocketAddr,
    admin: SocketAddr,
    hub: shruti_server::Hub,
    run: tokio::task::JoinHandle<Drained>,
    _signal: mpsc::Sender<()>,
}

async fn start(text: &str) -> Server {
    let plan = shruti_serve::config::check(text, &keys).unwrap();
    let started: Started = app::start(plan).await.unwrap();
    let (main, admin) = (started.addresses[0], started.addresses[1]);
    let hub = started.hub();
    let (signal, signals) = mpsc::channel(4);
    let run = tokio::spawn(started.until_drained(signals));
    Server {
        main,
        admin,
        hub,
        run,
        _signal: signal,
    }
}

fn target(address: SocketAddr, version: Version) -> Target {
    Target {
        address,
        version,
        tls: false,
    }
}

/// A plain HTTP request: status, `Retry-After`, body.
async fn request(
    address: SocketAddr,
    (method, path, bearer): (&str, &str, &str),
    body: &str,
) -> (u16, Option<String>, String) {
    let mut http = Http::new(target(address, Version::One)).await;
    let response = http
        .send(method, path, bearer, body.as_bytes().to_vec(), None)
        .await;
    let retry = response
        .headers()
        .get("retry-after")
        .map(|value| value.to_str().unwrap().to_owned());
    (response.status().as_u16(), retry, text(response).await)
}

async fn status(address: SocketAddr, path: &str) -> u16 {
    request(address, ("GET", path, DESK), "").await.0
}

fn open() -> Hello {
    Hello::Open {
        profile: "notes".to_owned(),
        role: Role::Speaker,
    }
}

fn attach(dictation: &DictationId, role: Role, received: u64) -> Hello {
    Hello::Attach {
        dictation: dictation.clone(),
        role,
        received: Seq(received),
    }
}

async fn client(kind: Kind, address: SocketAddr, hello: &Hello) -> Result<Client, Refusal> {
    let version = if kind == Kind::Grpc {
        Version::Two
    } else {
        Version::One
    };
    connect(kind, target(address, version), DESK, hello, &known()).await
}

async fn say(speaker: &mut Client, part: u32) {
    let ask = u64::from(part) * 2;
    speaker
        .send_async(ClientMessage {
            ask: ask + 1,
            command: frame(part),
        })
        .await;
    speaker
        .send_async(ClientMessage {
            ask: ask + 2,
            command: cut(part),
        })
        .await;
}

fn seqs(messages: &[ServerMessage]) -> Vec<u64> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => Some(event.seq.0),
            _ => None,
        })
        .collect()
}

/// The parts of the phrase events, in order.
fn phrase_parts(messages: &[ServerMessage]) -> Vec<u32> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => match &event.kind {
                EventKind::Phrase(phrase) => Some(phrase.part.0),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn dictation_of(messages: &[ServerMessage]) -> DictationId {
    messages
        .iter()
        .find_map(|message| match message {
            ServerMessage::Welcome { dictation, .. } => Some(dictation.clone()),
            _ => None,
        })
        .unwrap()
}

fn went_away(messages: &[ServerMessage]) -> bool {
    messages.last()
        == Some(&ServerMessage::GoAway {
            retry_after_ms: GO_AWAY_RETRY_MS,
        })
}

/// Waits until `ready` holds, at most `within`.
async fn until(within: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let began = Instant::now();
    while !ready() {
        if began.elapsed() > within {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    true
}

/// While the server drains: not ready but alive, and every new session or dictation refused.
async fn refuses_while_draining(server: &Server) {
    let mut readiness = 0;
    for _try in 0..100 {
        readiness = status(server.main, "/readyz").await;
        if readiness == 503 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(readiness, 503, "not ready at once");
    assert_eq!(status(server.main, "/healthz").await, 200, "still alive");
    assert!(until(Duration::from_secs(1), || server.hub.draining()).await);
    let draining = Refusal::Draining {
        retry_after_ms: GO_AWAY_RETRY_MS,
    };
    let refused = client(Kind::Ws, server.main, &open()).await.err();
    assert_eq!(refused, Some(draining), "a WebSocket hello");
    let grpc = client(Kind::Grpc, server.main, &open()).await.err();
    assert_eq!(grpc, Some(draining), "a gRPC hello");
    let hello = r#"{"kind":"open","profile":"notes","role":"speaker"}"#;
    let (code, retry, body) = request(server.main, ("POST", "/v1/sessions", DESK), hello).await;
    assert_eq!((code, retry.as_deref()), (503, Some("1")), "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["refusal"]["kind"], "draining");
    assert_eq!(body["refusal"]["retryAfterMs"], GO_AWAY_RETRY_MS);
    let wanted = r#"{"profile":"notes"}"#;
    let path = ("POST", "/v1/admin/dictations", ADMIN);
    let (code, _retry, body) = request(server.admin, path, wanted).await;
    assert_eq!(code, 503, "{body}");
    assert!(body.contains("draining"), "{body}");
    let (_code, _retry, numbers) = request(server.main, ("GET", "/metrics", DESK), "").await;
    assert!(numbers.contains("\nshruti_draining 1\n"), "{numbers}");
    assert!(numbers.contains("\nshruti_ready_seconds "), "{numbers}");
}

// covers: REQ-SERVE-058, REQ-SERVE-059
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drain_says_go_away_to_every_session_and_the_next_start_resumes_exactly() {
    let heard = recogniser().await;
    let folder = journal_folder("whole");
    let text = config(&folder, &heard.url);
    let server = start(&text).await;
    assert_eq!(status(server.main, "/readyz").await, 200);

    let mut speaker = client(Kind::Ws, server.main, &open()).await.unwrap();
    say(&mut speaker, 0).await;
    let before = speaker.receive_async().await;
    let dictation = dictation_of(&before);
    assert_eq!(phrase_parts(&before), vec![0]);
    let mut viewers = Vec::new();
    for kind in [Kind::Sse, Kind::Poll, Kind::Grpc] {
        let hello = attach(&dictation, Role::Viewer, 0);
        viewers.push(client(kind, server.main, &hello).await.unwrap());
    }

    // Part 1 is being heard (slowly) when the drain begins.
    heard.delay_ms.store(3_000, Ordering::SeqCst);
    let calls = heard.calls.load(Ordering::SeqCst);
    let speaking = tokio::spawn(async move {
        say(&mut speaker, 1).await;
        speaker.until_end().await
    });
    assert!(
        until(Duration::from_secs(5), || heard
            .calls
            .load(Ordering::SeqCst)
            > calls)
        .await
    );
    let began = Instant::now();
    let asked = ("POST", "/v1/admin/drain", ADMIN);
    let (code, _retry, body) = request(server.admin, asked, r#"{"graceMs": 10000}"#).await;
    assert_eq!(code, 202, "{body}");
    refuses_while_draining(&server).await;

    let spoken = speaking.await.unwrap();
    assert!(went_away(&spoken), "the speaker's last message: {spoken:?}");
    assert_eq!(
        phrase_parts(&spoken),
        vec![1],
        "the hearing under way ended"
    );
    for mut viewer in viewers {
        let seen = viewer.until_end().await;
        assert!(went_away(&seen), "a viewer's last message: {seen:?}");
    }
    let how = server.run.await.unwrap();
    assert_eq!(how, Drained::Quiet);
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "within the grace"
    );
    let last = *seqs(&before).iter().chain(&seqs(&spoken)).max().unwrap();

    // The next start rebuilds the dictation from its journal before it listens.
    heard.delay_ms.store(0, Ordering::SeqCst);
    let restarting = Instant::now();
    let server = start(&text).await;
    assert!(restarting.elapsed() < Duration::from_secs(5));
    assert_eq!(server.hub.dictation_ids(), vec![dictation.clone()]);
    let mut all = client(Kind::Ws, server.main, &attach(&dictation, Role::Viewer, 0))
        .await
        .unwrap();
    let everything = seqs(&all.receive_async().await);
    let latest = *everything.last().unwrap();
    assert_eq!(everything, (1..=latest).collect::<Vec<u64>>());
    let resumed = attach(&dictation, Role::Speaker, last);
    let mut speaker = client(Kind::Ws, server.main, &resumed).await.unwrap();
    let rest = speaker.receive_async().await;
    assert_eq!(seqs(&rest), ((last + 1)..=latest).collect::<Vec<u64>>());
    let again_from = rest.iter().find_map(|message| match message {
        ServerMessage::Note(shruti_core::Note::SendAgainFrom { part, .. }) => Some(part.0),
        _ => None,
    });
    assert_eq!(
        again_from,
        Some(2),
        "parts 0 and 1 are journalled: {rest:?}"
    );

    // A part sent again is heard once; the next part too.
    say(&mut speaker, 1).await;
    say(&mut speaker, 2).await;
    let after = speaker.receive_async().await;
    let mut every = client(Kind::Ws, server.main, &attach(&dictation, Role::Viewer, 0))
        .await
        .unwrap();
    let parts = phrase_parts(&every.receive_async().await);
    assert_eq!(parts, vec![0, 1, 2], "one phrase per part: {after:?}");
    let _left = std::fs::remove_dir_all(&folder);
}

// covers: REQ-SERVE-059
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_dictations_are_rebuilt_and_ready_within_five_seconds() {
    let heard = recogniser().await;
    let folder = journal_folder("twenty");
    let text = config(&folder, &heard.url);
    let server = start(&text).await;
    let mut dictations = Vec::new();
    for _ in 0..20 {
        let mut speaker = client(Kind::Ws, server.main, &open()).await.unwrap();
        say(&mut speaker, 0).await;
        say(&mut speaker, 1).await;
        dictations.push(dictation_of(&speaker.receive_async().await));
        speaker.leave_async().await;
    }
    let (code, _retry, _body) = request(server.admin, ("POST", "/v1/admin/drain", ADMIN), "").await;
    assert_eq!(code, 202);
    assert_eq!(server.run.await.unwrap(), Drained::Quiet);

    let restarting = Instant::now();
    let server = start(&text).await;
    let mut ready = 0;
    while ready != 200 && restarting.elapsed() < Duration::from_secs(5) {
        ready = status(server.main, "/readyz").await;
    }
    let took = restarting.elapsed();
    assert_eq!(ready, 200);
    assert!(took < Duration::from_secs(5), "ready after {took:?}");
    let mut rebuilt = server.hub.dictation_ids();
    rebuilt.sort();
    dictations.sort();
    assert_eq!(rebuilt, dictations);
    let (_code, _retry, numbers) = request(server.main, ("GET", "/metrics", DESK), "").await;
    let seconds: f64 = numbers
        .lines()
        .find_map(|line| line.strip_prefix("shruti_ready_seconds "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(seconds < 5.0, "{numbers}");
    let _left = std::fs::remove_dir_all(&folder);
}

/// The commits of one pull that are events (not reports).
async fn pulled_events(admin: SocketAddr) -> Vec<Value> {
    let path = ("GET", "/v1/admin/commits?max=1000", ADMIN);
    let (code, _retry, body) = request(admin, path, "").await;
    assert_eq!(code, 200, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    body["commits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|commit| commit.get("seq").is_some())
        .cloned()
        .collect()
}

/// The host's view of one dictation in `GET /v1/admin/dictations`.
async fn listed(admin: SocketAddr, dictation: &str) -> Value {
    let (code, _retry, body) = request(admin, ("GET", "/v1/admin/dictations", ADMIN), "").await;
    assert_eq!(code, 200, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    body["dictations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|found| found["dictationId"] == dictation)
        .cloned()
        .unwrap()
}

/// Every commit names the dictation's tenant and person.
fn all_named(commits: &[Value]) {
    for commit in commits {
        assert_eq!(commit["tenant"], "tenant-1", "{commit}");
        assert_eq!(commit["onBehalfOf"], "person-a", "{commit}");
    }
}

// covers: REQ-SERVE-063
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_keeps_what_the_host_opened_with_and_its_pull_goes_on_after_its_ack() {
    let heard = recogniser().await;
    let folder = journal_folder("details");
    let text = config(&folder, &heard.url);
    let server = start(&text).await;
    let wanted =
        r#"{"profile":"notes","onBehalfOf":"person-a","tenant":"tenant-1","label":"note"}"#;
    let (code, _retry, body) = request(
        server.admin,
        ("POST", "/v1/admin/dictations", ADMIN),
        wanted,
    )
    .await;
    assert_eq!(code, 201, "{body}");
    let opened: Value = serde_json::from_str(&body).unwrap();
    let id = opened["dictationId"].as_str().unwrap().to_owned();
    let dictation = DictationId::parse(&id).unwrap();
    let mut speaker = client(Kind::Ws, server.main, &attach(&dictation, Role::Speaker, 0))
        .await
        .unwrap();
    say(&mut speaker, 0).await;
    let before = speaker.receive_async().await;
    let last = *seqs(&before).last().unwrap();
    let first_pull = pulled_events(server.admin).await;
    assert!(first_pull.len() >= 2, "{first_pull:?}");
    all_named(&first_pull);
    // The host stored them all but acked only the first: the rest must come again.
    let ack = json!({ "acks": [{ "dictationId": id, "seq": 1 }] }).to_string();
    let (code, _retry, body) =
        request(server.admin, ("POST", "/v1/admin/commits/ack", ADMIN), &ack).await;
    assert_eq!(code, 204, "{body}");
    let (code, _retry, _body) = request(server.admin, ("POST", "/v1/admin/drain", ADMIN), "").await;
    assert_eq!(code, 202);
    assert_eq!(server.run.await.unwrap(), Drained::Quiet);

    let server = start(&text).await;
    let shown = listed(server.admin, &id).await;
    assert_eq!(shown["profile"], "notes", "{shown}");
    assert_eq!(shown["tenant"], "tenant-1", "{shown}");
    assert_eq!(shown["onBehalfOf"], "person-a", "{shown}");
    assert_eq!(shown["label"], "note", "{shown}");
    assert_eq!(shown["ackedSeq"], 1, "{shown}");
    let again = pulled_events(server.admin).await;
    assert_eq!(
        again.first().map(|commit| commit["seq"].clone()),
        Some(json!(2))
    );
    all_named(&again);
    let mut speaker = client(
        Kind::Ws,
        server.main,
        &attach(&dictation, Role::Speaker, last),
    )
    .await
    .unwrap();
    let _caught_up = speaker.receive_async().await;
    say(&mut speaker, 1).await;
    let after = speaker.receive_async().await;
    assert_eq!(phrase_parts(&after), vec![1], "{after:?}");
    let newest = pulled_events(server.admin).await;
    assert!(newest.len() > again.len(), "{newest:?}");
    assert!(
        newest
            .iter()
            .all(|commit| commit["seq"].as_u64().unwrap() >= 2)
    );
    all_named(&newest);
    let _left = std::fs::remove_dir_all(&folder);
}

// covers: REQ-SERVE-064
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_pull_gets_the_first_phrase_at_once_while_the_next_part_is_heard() {
    let heard = recogniser().await;
    let folder = journal_folder("first-phrase");
    let server = start(&config(&folder, &heard.url)).await;
    // A long poll waits before the dictation even exists.
    let admin = server.admin;
    let waiting = tokio::spawn(async move {
        let path = ("GET", "/v1/admin/commits?max=200&waitMs=20000", ADMIN);
        let began = Instant::now();
        let (code, _retry, body) = request(admin, path, "").await;
        (code, body, began.elapsed())
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let wanted = r#"{"profile":"notes","onBehalfOf":"person-a","tenant":"tenant-1"}"#;
    let (code, _retry, body) = request(
        server.admin,
        ("POST", "/v1/admin/dictations", ADMIN),
        wanted,
    )
    .await;
    assert_eq!(code, 201, "{body}");
    let (code, body, took) = waiting.await.unwrap();
    assert_eq!(code, 200, "{body}");
    assert!(
        took < Duration::from_millis(1_000),
        "the open's events woke the waiting pull after {took:?}: {body}"
    );
    let opened: Value = serde_json::from_str(&body).unwrap();
    let id = opened["commits"][0]["dictationId"]
        .as_str()
        .unwrap()
        .to_owned();
    let dictation = DictationId::parse(&id).unwrap();
    let mut acked = 0;
    let ack = |seq: u64| json!({ "acks": [{ "dictationId": id, "seq": seq }] }).to_string();
    // Each part takes 1.5 s to hear; part 1 is heard right after part 0's phrase.
    heard.delay_ms.store(1_500, Ordering::SeqCst);
    let mut speaker = client(Kind::Ws, server.main, &attach(&dictation, Role::Speaker, 0))
        .await
        .unwrap();
    let sent = Instant::now();
    let speaking = tokio::spawn(async move {
        say(&mut speaker, 0).await;
        say(&mut speaker, 1).await;
        speaker.receive_async().await
    });
    let pulled_at = loop {
        assert!(sent.elapsed() < Duration::from_secs(10), "no phrase pulled");
        let commits = pulled_events(server.admin).await;
        let ours: Vec<&Value> = commits
            .iter()
            .filter(|commit| commit["dictationId"] == id.as_str())
            .collect();
        if ours
            .iter()
            .any(|commit| commit["event"]["kind"] == "phrase")
        {
            break sent.elapsed();
        }
        if let Some(last) = ours
            .iter()
            .filter_map(|commit| commit["seq"].as_u64())
            .max()
        {
            acked = acked.max(last);
            let (code, _retry, _body) = request(
                server.admin,
                ("POST", "/v1/admin/commits/ack", ADMIN),
                &ack(acked),
            )
            .await;
            assert_eq!(code, 204);
        }
        let path = ("GET", "/v1/admin/commits?max=200&waitMs=20000", ADMIN);
        let (code, _retry, _body) = request(server.admin, path, "").await;
        assert_eq!(code, 200);
    };
    assert!(
        pulled_at < Duration::from_millis(2_300),
        "the first phrase (heard after 1.5 s) was pulled after {pulled_at:?}, \
         behind part 1's hearing"
    );
    let _spoken = speaking.await.unwrap();
    let _left = std::fs::remove_dir_all(&folder);
}

/// Writes the config of a binary test; its path.
#[cfg(unix)]
fn config_file(name: &str, text: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("shruti-drain-{name}-{}.toml", std::process::id()));
    std::fs::write(&path, text).unwrap();
    path
}

#[cfg(unix)]
const KEYS: [(&str, &str); 2] = [("DESK_TOKEN", DESK), ("ADMIN_TOKEN", ADMIN)];

// covers: REQ-SERVE-058, REQ-SERVE-059
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sigterm_drains_the_binary_which_ends_with_0_and_resumes_from_its_journal() {
    use harness::process::Process;
    let heard = recogniser().await;
    let folder = journal_folder("sigterm");
    let path = config_file("sigterm", &config(&folder, &heard.url));
    let mut running = Process::start(&path, &KEYS);
    let mut speaker = client(Kind::Ws, running.address, &open()).await.unwrap();
    say(&mut speaker, 0).await;
    let before = speaker.receive_async().await;
    let dictation = dictation_of(&before);
    let last = *seqs(&before).last().unwrap();
    running.signal("TERM");
    let seen = speaker.until_end().await;
    assert!(went_away(&seen), "{seen:?}");
    let status = running
        .ended_within(Duration::from_secs(10))
        .expect("it ended");
    assert_eq!(status.code(), Some(0));
    let log = running.log();
    assert!(log.contains("draining grace_ms=10000"), "{log}");
    assert!(log.contains("drained ms="), "{log}");
    assert!(log.contains("stopped"), "{log}");
    drop(running);

    let running = Process::start(&path, &KEYS);
    let resumed = attach(&dictation, Role::Speaker, last);
    let mut speaker = client(Kind::Ws, running.address, &resumed).await.unwrap();
    let rest = speaker.receive_async().await;
    let after = seqs(&rest);
    assert!(!after.is_empty() && after[0] == last + 1, "{rest:?}");
    let log = running.log();
    assert!(
        log.contains("journal rebuilt=1 expired=0 broken=0 ms="),
        "{log}"
    );
    assert!(log.contains("ready ms="), "{log}");
    let _left = std::fs::remove_dir_all(&folder);
}

// covers: REQ-SERVE-060
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_sigterm_ends_the_binary_at_once_with_its_journal_whole() {
    use harness::process::Process;
    let heard = recogniser().await;
    let folder = journal_folder("twice");
    let path = config_file("twice", &config(&folder, &heard.url));
    let mut running = Process::start(&path, &KEYS);
    let mut speaker = client(Kind::Ws, running.address, &open()).await.unwrap();
    say(&mut speaker, 0).await;
    let _before = speaker.receive_async().await;
    heard.delay_ms.store(5_000, Ordering::SeqCst);
    let calls = heard.calls.load(Ordering::SeqCst);
    let speaking = tokio::spawn(async move {
        say(&mut speaker, 1).await;
        speaker.until_end().await
    });
    assert!(
        until(Duration::from_secs(5), || heard
            .calls
            .load(Ordering::SeqCst)
            > calls)
        .await
    );
    running.signal("TERM");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let began = Instant::now();
    running.signal("TERM");
    let status = running
        .ended_within(Duration::from_secs(4))
        .expect("it ended at once");
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "not after the hearing"
    );
    assert_eq!(status.code(), Some(0));
    assert!(
        running.log().contains("stopped at_once=true"),
        "{}",
        running.log()
    );
    drop(speaking);
    drop(running);

    heard.delay_ms.store(0, Ordering::SeqCst);
    let running = Process::start(&path, &KEYS);
    let log = running.log();
    assert!(
        log.contains("journal rebuilt=1 expired=0 broken=0"),
        "{log}"
    );
    let _left = std::fs::remove_dir_all(&folder);
}
