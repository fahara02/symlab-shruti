//! The `shruti-server` binary end to end: a whole dictation with a scripted recogniser over
//! WebSocket (binary sound) and gRPC, `--check-config`, nobody let in without an `[authorise]`
//! section, logs without text or tokens, and a graceful stop.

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

use std::io::{BufRead as _, BufReader};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harness::client::{Kind, connect};
use harness::net::{Http, Target, Version, text};
use harness::server::runtime;
use shruti_core::{EventKind, PartNo, Settings};
use shruti_server::contract::fixture::{cut, frame};
use shruti_server::{ClientCommand, ClientMessage, Hello, Refusal, Role, ServerMessage};

const HEARD: &str = "pump four is running";
const TOKEN: &str = "token-of-the-test-desk";

/// The settings of the profile, as JSON and as checked settings.
const SETTINGS: &str = r#"{ "language": "en", "languages": [{ "code": "en", "scripts": ["latin"] }],
    "recognisers": [{ "name": "stand-in" }], "layout": { "fields": [{ "id": "notes" }] },
    "keepsSound": true, "liveWords": false, "placement": false }"#;

fn known() -> Vec<Settings> {
    let value = serde_json::from_str(SETTINGS).unwrap();
    let draft = shruti_json::read_settings(&value, "settings").unwrap();
    vec![Settings::check(&draft).unwrap()]
}

fn config(authorise: &str) -> String {
    format!(
        r#"
[server]
listen = [{{ address = "127.0.0.1:0" }}]
shutdown_seconds = 2

{authorise}

[recognisers.stand-in]
kind = "scripted"
text = "{HEARD}"

[profiles.notes.settings]
language = "en"
languages = [{{ code = "en", scripts = ["latin"] }}]
recognisers = [{{ name = "stand-in" }}]
layout = {{ fields = [{{ id = "notes" }}] }}
keepsSound = true
liveWords = false
placement = false
"#
    )
}

const TOKENS: &str = r#"
[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "SHRUTI_TEST_TOKEN"
roles = ["speaker", "editor", "viewer"]
"#;

fn write_config(name: &str, text: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("shruti-serve-bin-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

/// The binary, running, with its log collected.
struct Running {
    child: Child,
    log: Arc<Mutex<Vec<String>>>,
    address: SocketAddr,
}

impl Running {
    fn start(name: &str, text: &str) -> Running {
        let path = write_config(name, text);
        let path = path.to_str().unwrap().to_owned();
        Running::with_arguments(&["--config", &path])
    }

    fn demo() -> Running {
        Running::with_arguments(&["--demo", "--listen", "127.0.0.1:0"])
    }

    fn with_arguments(arguments: &[&str]) -> Running {
        Running::spawn(arguments, None)
    }

    /// The binary with its working folder, home, data, cache, state, config and temporary
    /// folders all inside `home`.
    fn spawn(arguments: &[&str], home: Option<&std::path::Path>) -> Running {
        let mut command = Command::new(env!("CARGO_BIN_EXE_shruti-server"));
        command
            .args(arguments)
            .env("SHRUTI_TEST_TOKEN", TOKEN)
            .stderr(Stdio::piped());
        if let Some(home) = home {
            command.current_dir(home);
            for (variable, folder) in FOLDERS {
                let path = home.join(folder);
                std::fs::create_dir_all(&path).unwrap();
                command.env(variable, &path);
            }
        }
        let mut child = command.spawn().unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let collected = Arc::clone(&log);
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                collected.lock().unwrap().push(line);
            }
        });
        let since = Instant::now();
        let address = loop {
            let found = log.lock().unwrap().iter().find_map(|line| {
                line.strip_prefix("shruti-server: listening address=")
                    .map(|address| address.parse::<SocketAddr>().unwrap())
            });
            if let Some(address) = found {
                break address;
            }
            assert!(
                since.elapsed() < Duration::from_secs(20),
                "the server did not start"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        Running {
            child,
            log,
            address,
        }
    }

    fn log(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _gone = self.child.kill();
        let _reaped = self.child.wait();
    }
}

/// Says one part, stops, and returns everything the speaker got.
fn dictate(kind: Kind, address: SocketAddr, binary_sound: bool) -> Vec<ServerMessage> {
    let runtime = runtime();
    let version = Version::Two;
    let version = if kind == Kind::Ws {
        Version::One
    } else {
        version
    };
    let target = Target {
        address,
        version,
        tls: false,
    };
    let open = Hello::Open {
        profile: "notes".to_owned(),
        role: Role::Speaker,
    };
    runtime.block_on(async {
        let mut speaker = connect(kind, target, TOKEN, &open, &known()).await.unwrap();
        if binary_sound {
            speaker.set_binary_sound();
        }
        speaker
            .send_async(ClientMessage {
                ask: 1,
                command: frame(0),
            })
            .await;
        speaker
            .send_async(ClientMessage {
                ask: 2,
                command: cut(0),
            })
            .await;
        let stop = ClientCommand::Stop {
            next_part: PartNo(1),
        };
        speaker
            .send_async(ClientMessage {
                ask: 3,
                command: stop,
            })
            .await;
        let messages = speaker.receive_async().await;
        speaker.leave_async().await;
        messages
    })
}

fn heard_and_finished(messages: &[ServerMessage]) {
    let phrase = messages.iter().find_map(|message| match message {
        ServerMessage::Event(event) => match &event.kind {
            EventKind::Phrase(phrase) => Some(phrase.text.as_str().to_owned()),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(phrase.as_deref(), Some(HEARD));
    let finished = messages.iter().any(|message| {
        let ServerMessage::Event(event) = message else {
            return false;
        };
        matches!(event.kind, EventKind::Finished { .. })
    });
    assert!(finished, "the dictation finished: {messages:?}");
}

// covers: REQ-SERVE-002, REQ-SERVE-008
#[test]
fn a_whole_dictation_runs_through_the_binary_over_websocket_and_grpc() {
    let running = Running::start("whole.toml", &config(TOKENS));
    heard_and_finished(&dictate(Kind::Ws, running.address, true));
    heard_and_finished(&dictate(Kind::Grpc, running.address, false));
    heard_and_finished(&dictate(Kind::Sse, running.address, false));
    let log = running.log();
    assert!(!log.contains(HEARD), "no heard text in the log");
    assert!(!log.contains(TOKEN), "no token in the log");
    assert!(!log.contains("desk"), "no principal in the log");
}

/// The HTTP status of a WebSocket upgrade with a bearer token.
async fn websocket_status(address: SocketAddr, bearer: &str) -> u16 {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    let mut request = format!("ws://{address}/v1/ws")
        .into_client_request()
        .unwrap();
    let headers = request.headers_mut();
    headers.insert("authorization", format!("Bearer {bearer}").parse().unwrap());
    headers.insert("sec-websocket-protocol", "shruti.v1".parse().unwrap());
    let stream = tokio::net::TcpStream::connect(address).await.unwrap();
    match tokio_tungstenite::client_async(request, stream).await {
        Ok((_socket, response)) => response.status().as_u16(),
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => response.status().as_u16(),
        Err(other) => panic!("{other}"),
    }
}

/// The status of a gRPC session that never says hello.
async fn grpc_session_status(target: Target, bearer: &str) -> tonic::Code {
    use shruti_serve::proto::v1::ClientEnvelope;
    use shruti_serve::proto::v1::hub_client::HubClient;
    let mut client = HubClient::new(harness::grpc::channel(target).await);
    let (_sender, receiver) = tokio::sync::mpsc::channel::<ClientEnvelope>(1);
    let mut request = tonic::Request::new(tokio_stream::wrappers::ReceiverStream::new(receiver));
    let value = format!("Bearer {bearer}").parse().unwrap();
    request.metadata_mut().insert("authorization", value);
    let answered = tokio::time::timeout(Duration::from_secs(5), client.session(request)).await;
    match answered.expect("answered before any hello") {
        Ok(_stream) => tonic::Code::Ok,
        Err(status) => status.code(),
    }
}

// covers: REQ-SERVE-005, REQ-SERVE-025
#[test]
fn without_an_authorise_section_nobody_gets_in() {
    let running = Running::start("deny.toml", &config(""));
    let runtime = runtime();
    let open = Hello::Open {
        profile: "notes".to_owned(),
        role: Role::Speaker,
    };
    let sse = Target {
        address: running.address,
        version: Version::One,
        tls: false,
    };
    let refused = runtime.block_on(connect(Kind::Sse, sse, TOKEN, &open, &known()));
    assert!(matches!(refused, Err(Refusal::NotAllowed)));
    // An unknown caller holds no socket and no stream: refused before any hello.
    assert_eq!(
        runtime.block_on(websocket_status(running.address, TOKEN)),
        401
    );
    let target = Target {
        address: running.address,
        version: Version::Two,
        tls: false,
    };
    let code = runtime.block_on(grpc_session_status(target, TOKEN));
    assert_eq!(code, tonic::Code::Unauthenticated);
    let described = runtime.block_on(harness::grpc::describe(target, Some(TOKEN)));
    assert_eq!(described.unwrap_err().code(), tonic::Code::Unauthenticated);
    let status = runtime.block_on(async {
        let mut http = Http::new(target).await;
        http.send("GET", "/v1/describe", TOKEN, Vec::new(), None)
            .await
            .status()
    });
    assert_eq!(status, 403);
}

// covers: REQ-SERVE-005
#[test]
fn a_known_token_may_describe_the_hub() {
    let running = Running::start("describe.toml", &config(TOKENS));
    let runtime = runtime();
    let target = Target {
        address: running.address,
        version: Version::One,
        tls: false,
    };
    let description = runtime.block_on(harness::grpc::describe(
        Target {
            version: Version::Two,
            ..target
        },
        Some(TOKEN),
    ));
    assert_eq!(description.unwrap().profiles[0].name, "notes");
    let body = runtime.block_on(async {
        let mut http = Http::new(target).await;
        text(
            http.send("GET", "/v1/describe", TOKEN, Vec::new(), None)
                .await,
        )
        .await
    });
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["profiles"][0]["sampleRateHz"], 16_000);
    let wrong = runtime.block_on(harness::grpc::describe(
        Target {
            version: Version::Two,
            ..target
        },
        Some("not-a-token"),
    ));
    assert!(wrong.is_err());
}

fn check(name: &str, text: &str, with_token: bool) -> (Option<i32>, String) {
    let path = write_config(name, text);
    let mut command = Command::new(env!("CARGO_BIN_EXE_shruti-server"));
    command.arg("--config").arg(&path).arg("--check-config");
    if with_token {
        command.env("SHRUTI_TEST_TOKEN", TOKEN);
    } else {
        command.env_remove("SHRUTI_TEST_TOKEN");
    }
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

// covers: REQ-SERVE-007
#[test]
fn check_config_accepts_a_good_file() {
    let (code, log) = check("good.toml", &config(TOKENS), true);
    assert_eq!(code, Some(0), "{log}");
    assert!(log.contains("config-good"));
}

// covers: REQ-SERVE-007
#[test]
fn check_config_names_every_problem_without_secrets() {
    let broken = config(TOKENS)
        .replace(
            "name = \"stand-in\" }]\nlayout",
            "name = \"elsewhere\" }]\nlayout",
        )
        .replace(
            "shutdown_seconds = 2",
            "shutdown_seconds = 2\n[journal]\nkeep = \"tape\"",
        );
    let (code, log) = check("bad.toml", &broken, false);
    assert_eq!(code, Some(2), "{log}");
    assert!(log.contains("SHRUTI_TEST_TOKEN is not set"), "{log}");
    assert!(
        log.contains("no recogniser elsewhere is configured"),
        "{log}"
    );
    assert!(log.contains("journal.keep"), "{log}");
}

// covers: REQ-SERVE-007
#[test]
fn check_config_refuses_unknown_sections() {
    let (code, log) = check(
        "unknown.toml",
        &format!("{}\n[mystery]\n", config(TOKENS)),
        true,
    );
    assert_eq!(code, Some(2), "{log}");
    assert!(!log.contains(TOKEN));
}

// covers: REQ-SERVE-009
#[cfg(unix)]
#[test]
fn a_stop_signal_shuts_down_gracefully() {
    let mut running = Running::start("stop.toml", &config(TOKENS));
    let killed = Command::new("kill")
        .arg("-TERM")
        .arg(running.child.id().to_string())
        .status()
        .unwrap();
    assert!(killed.success());
    let since = Instant::now();
    let status = loop {
        if let Some(status) = running.child.try_wait().unwrap() {
            break status;
        }
        assert!(
            since.elapsed() < Duration::from_secs(10),
            "it stopped in time"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
    std::thread::sleep(Duration::from_millis(100));
    assert!(running.log().contains("stopped"));
}

/// The value of one series in a Prometheus text.
fn series(text: &str, name: &str) -> u64 {
    text.lines()
        .find_map(|line| {
            line.strip_prefix(name)
                .and_then(|rest| rest.strip_prefix(' '))
        })
        .map_or(0, |value| value.parse().unwrap())
}

// covers: REQ-METRICS-001, REQ-METRICS-002, REQ-METRICS-004, REQ-SERVE-030
#[test]
fn the_numbers_move_as_a_dictation_runs_and_hold_no_text() {
    let marked = config(TOKENS).replace(HEARD, "zebracrossing marked");
    let marked = marked.replace(
        "shutdown_seconds = 2",
        "shutdown_seconds = 2\nmetrics_address = \"127.0.0.1:0\"",
    );
    let running = Running::start("metrics.toml", &marked);
    let runtime = runtime();
    let target = Target {
        address: running.address,
        version: Version::One,
        tls: false,
    };
    let get_from = |address: SocketAddr, bearer: &str| {
        runtime.block_on(async {
            let mut http = Http::new(Target { address, ..target }).await;
            let response = http.send("GET", "/metrics", bearer, Vec::new(), None).await;
            (response.status(), text(response).await)
        })
    };
    let metrics_address = loop {
        let log = running.log();
        let found = log
            .lines()
            .filter_map(|line| line.strip_prefix("shruti-server: listening address="))
            .nth(1)
            .map(|address| address.parse::<SocketAddr>().unwrap());
        if let Some(address) = found {
            break address;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let scrape = |bearer: &str| get_from(metrics_address, bearer);
    // On the main listener the numbers are for the role `metrics` only, which the desk lacks.
    assert_eq!(get_from(running.address, TOKEN).0, 403);
    assert_eq!(get_from(running.address, "not-a-token").0, 403);
    let (status, before) = scrape("");
    assert_eq!(status, 200);
    assert_eq!(series(&before, "shruti_phrases_total"), 0);
    let messages = dictate(Kind::Ws, running.address, true);
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, ServerMessage::Event(_)))
    );
    let (_status, after) = scrape("");
    assert_eq!(series(&after, "shruti_phrases_total"), 1, "{after}");
    assert_eq!(series(&after, "shruti_events_total{kind=\"phrase\"}"), 1);
    assert!(series(&after, "shruti_events_total{kind=\"started\"}") >= 1);
    assert_eq!(series(&after, "shruti_events_total{kind=\"finished\"}"), 1);
    let answered = "shruti_hearings_total{recogniser=\"stand-in\",outcome=\"answered\"}";
    assert!(series(&after, answered) >= 1, "{after}");
    assert_eq!(series(&after, "shruti_cut_to_phrase_ms_count"), 1);
    assert!(series(&after, "shruti_hearing_ms_count{recogniser=\"stand-in\"}") >= 1);
    assert!(series(&after, "shruti_journal_appends_total") >= 3);
    assert!(series(&after, "shruti_steps_total") >= 3);
    assert_eq!(
        series(&after, "shruti_sessions{role=\"speaker\"}"),
        0,
        "the speaker left"
    );
    assert!(
        !after.contains("zebracrossing"),
        "no heard text in the numbers"
    );
    assert!(!after.contains("marked"));
}

/// A plain HTTP request to the running binary: status, headers' content-security-policy, body.
fn get(address: SocketAddr, path: &str, bearer: &str) -> (u16, Option<String>, String) {
    let runtime = runtime();
    let target = Target {
        address,
        version: Version::One,
        tls: false,
    };
    runtime.block_on(async {
        let mut http = Http::new(target).await;
        let response = http.send("GET", path, bearer, Vec::new(), None).await;
        let policy = response
            .headers()
            .get("content-security-policy")
            .map(|value| value.to_str().unwrap().to_owned());
        (response.status().as_u16(), policy, text(response).await)
    })
}

// covers: REQ-SERVE-012, REQ-SERVE-013
#[test]
fn the_demo_serves_its_console_and_says_it_is_alive_and_ready() {
    let running = Running::demo();
    let (status, policy, page) = get(running.address, "/", "");
    assert_eq!(status, 200);
    assert!(page.contains("Shruti console"));
    assert!(
        !page.contains("https://"),
        "no CDN: everything is in the page"
    );
    assert!(policy.unwrap().contains("connect-src 'self'"));
    assert_eq!(get(running.address, "/healthz", "").0, 200);
    let since = Instant::now();
    while get(running.address, "/readyz", "").0 != 200 {
        assert!(since.elapsed() < Duration::from_secs(10), "ready in time");
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = running.log();
    assert!(log.contains("console url=http://127.0.0.1:"), "{log}");
    assert!(log.contains("heard-words-stay-on-this-computer"), "{log}");
}

// covers: REQ-SERVE-013
#[test]
fn without_allow_local_there_is_no_console_but_health_needs_no_token() {
    let running = Running::start("no-console.toml", &config(TOKENS));
    assert_eq!(get(running.address, "/", "").0, 404);
    assert_eq!(get(running.address, "/healthz", "").0, 200);
    let (status, _policy, body) = get(running.address, "/readyz", "");
    assert_eq!(status, 200);
    assert_eq!(body.trim(), "ready", "no detail");
}

/// Opens a session over long polling, says parts with binary sound, and gathers every message.
fn dictate_by_polling(address: SocketAddr, profile: &str, parts: u32) -> Vec<serde_json::Value> {
    let runtime = runtime();
    let target = Target {
        address,
        version: Version::One,
        tls: false,
    };
    runtime.block_on(async {
        let mut http = Http::new(target).await;
        let hello = format!(r#"{{"kind":"open","profile":"{profile}","role":"speaker"}}"#);
        let opened = http
            .send("POST", "/v1/sessions", "", hello.into_bytes(), None)
            .await;
        assert_eq!(opened.status(), 201);
        let value: serde_json::Value = serde_json::from_str(&text(opened).await).unwrap();
        let session = value["session"].as_str().unwrap().to_owned();
        for part in 0..parts {
            let sound = harness::encode::sound_bytes(&ClientMessage {
                ask: u64::from(part) * 2 + 1,
                command: frame(part),
            });
            let path = format!("/v1/sessions/{session}/sound");
            assert_eq!(
                http.send("POST", &path, "", sound, None).await.status(),
                200
            );
            let cut = harness::encode::command_json(&ClientMessage {
                ask: u64::from(part) * 2 + 2,
                command: cut(part),
            });
            let path = format!("/v1/sessions/{session}/commands");
            let answered = http
                .send("POST", &path, "", cut.to_string().into_bytes(), None)
                .await;
            assert_eq!(answered.status(), 200);
        }
        let mut messages = Vec::new();
        let mut after = 0;
        for _round in 0..4 {
            let path = format!("/v1/sessions/{session}/events?after={after}&wait=1");
            let polled = http.send("GET", &path, "", Vec::new(), None).await;
            let value: serde_json::Value = serde_json::from_str(&text(polled).await).unwrap();
            for message in value["messages"].as_array().unwrap() {
                if let Some(seq) = message["event"]["seq"].as_u64() {
                    after = seq;
                }
                messages.push(message.clone());
            }
        }
        messages
    })
}

// covers: REQ-SERVE-015, REQ-SERVE-010
#[test]
fn the_rule_placer_fills_the_demo_form() {
    let running = Running::demo();
    let messages = dictate_by_polling(running.address, "inspection", 2);
    let placed: Vec<&serde_json::Value> = messages
        .iter()
        .filter(|message| message["event"]["kind"] == "placed")
        .collect();
    assert!(!placed.is_empty(), "{messages:?}");
    let fields: Vec<&str> = placed
        .iter()
        .flat_map(|message| message["event"]["placement"]["changes"].as_array().unwrap())
        .filter_map(|change| change["item"]["place"]["field"].as_str())
        .collect();
    assert!(fields.contains(&"valves"), "{fields:?}");
}

// covers: REQ-SERVE-015
#[cfg(feature = "ai-placers")]
#[test]
fn an_ai_placer_is_announced_and_its_key_never_shown() {
    let with_ai = config(TOKENS).replace(
        "placement = false",
        "placement = true\n[profiles.notes.placer]\nai = \"openai\"\n\
         base_url = \"http://127.0.0.1:9\"\nmodel = \"local-model\"\n\
         key_env = \"SHRUTI_TEST_TOKEN\"\nfallback = \"rules\"",
    );
    let running = Running::start("ai.toml", &with_ai);
    let log = running.log();
    assert!(log.contains("placer=ai"), "{log}");
    assert!(log.contains("heard-words-leave-this-computer"), "{log}");
    assert!(!log.contains(TOKEN));
}

// covers: REQ-SERVE-016
#[test]
fn grpc_reflection_lists_the_hub_with_no_proto_file() {
    use tonic_reflection::pb::v1::ServerReflectionRequest;
    use tonic_reflection::pb::v1::server_reflection_client::ServerReflectionClient;
    use tonic_reflection::pb::v1::server_reflection_request::MessageRequest;
    use tonic_reflection::pb::v1::server_reflection_response::MessageResponse;
    let running = Running::demo();
    let runtime = runtime();
    let target = Target {
        address: running.address,
        version: Version::Two,
        tls: false,
    };
    let services = runtime.block_on(async {
        let mut client = ServerReflectionClient::new(harness::grpc::channel(target).await);
        let request = ServerReflectionRequest {
            host: String::new(),
            message_request: Some(MessageRequest::ListServices(String::new())),
        };
        let mut answers = client
            .server_reflection_info(tokio_stream::iter(vec![request]))
            .await
            .unwrap()
            .into_inner();
        let answer = answers.message().await.unwrap().unwrap();
        match answer.message_response.unwrap() {
            MessageResponse::ListServicesResponse(list) => list
                .service
                .into_iter()
                .map(|service| service.name)
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        }
    });
    assert!(
        services.contains(&"shruti.v1.Hub".to_owned()),
        "{services:?}"
    );
}

/// The folders a program might write to, and where the test puts them.
const FOLDERS: [(&str, &str); 8] = [
    ("HOME", "home"),
    ("XDG_DATA_HOME", "data"),
    ("XDG_CACHE_HOME", "cache"),
    ("XDG_STATE_HOME", "state"),
    ("XDG_CONFIG_HOME", "config"),
    ("TMPDIR", "tmp"),
    ("TMP", "tmp"),
    ("TEMP", "tmp"),
];

/// Every file under a folder, at any depth.
fn files_under(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut pending = vec![folder.to_path_buf()];
    let mut files = Vec::new();
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

// covers: REQ-SERVE-018
#[test]
fn a_dictation_with_the_memory_journal_writes_no_file_and_logs_no_text() {
    let marked = config(TOKENS).replace(HEARD, "zebracrossing marked");
    let path = write_config("memory.toml", &marked);
    let home = std::env::temp_dir().join(format!("shruti-serve-home-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let running = Running::spawn(&["--config", path.to_str().unwrap()], Some(&home));
    let messages = dictate(Kind::Ws, running.address, true);
    assert!(
        messages
            .iter()
            .any(|message| matches!(message, ServerMessage::Event(_)))
    );
    drop(dictate(Kind::Sse, running.address, false));
    let written = files_under(&home);
    assert!(written.is_empty(), "files written: {written:?}");
    let log = running.log();
    for secret in ["zebracrossing", "marked", TOKEN, "desk"] {
        assert!(!log.contains(secret), "the log holds {secret}");
    }
}
