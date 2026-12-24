//! The `shruti-bench` binary end to end: a manifest and clips in a folder of their own, an HTTP
//! recogniser on a fake server on this computer whose key comes from an environment variable,
//! the table on stdout and the JSON report in a file.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use shruti_bench::wav::{Sound, write_wav};

const BINARY: &str = env!("CARGO_BIN_EXE_shruti-bench");
const KEY: &str = "sk-bench-key-never-shown";

/// A folder of its own for one test, emptied first.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("shruti-bench-{name}-{}", std::process::id()));
    let _absent = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn manifest(address: &str) -> String {
    format!(
        r#"
[[languages]]
code = "en"
decisive = ["not", "left", "right"]

[[clips]]
name = "valve"
sound = "valve.wav"
language = "en"
said = "the valve is not open"

[[clips]]
name = "door"
sound = "door.wav"
language = "en"
said = "close the left door"

[recognisers.hosted]
kind = "http"
url = "{address}"
model = "small"
key_env = "SHRUTI_BENCH_TEST_KEY"
"#
    )
}

fn write_clips(folder: &std::path::Path) {
    for name in ["valve.wav", "door.wav"] {
        let sound = Sound {
            samples: vec![200; 16_000],
            rate_hz: 16_000,
        };
        std::fs::write(folder.join(name), write_wav(&sound)).unwrap();
    }
}

/// A server that answers the requests in turn with these texts, and keeps each request's
/// authorisation header.
fn server(answers: &'static [&'static str]) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let keys = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&keys);
    let next = AtomicUsize::new(0);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let (mut length, mut key) = (0, String::new());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let lower = line.to_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if lower.starts_with("authorization:") {
                    key = line["authorization:".len()..].trim().to_owned();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            kept.lock().unwrap().push(key);
            let text = answers[next.fetch_add(1, Ordering::SeqCst) % answers.len()];
            let body = format!(r#"{{"text":"{text}"}}"#);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            writer.write_all(head.as_bytes()).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
    });
    (address, keys)
}

// covers: REQ-BENCH-006, REQ-BENCH-008
#[test]
fn the_binary_measures_an_http_recogniser_and_writes_both_reports() {
    let (address, keys) = server(&["The valve is open.", "Close the left door."]);
    let folder = folder("run");
    write_clips(&folder);
    std::fs::write(folder.join("bench.toml"), manifest(&address)).unwrap();
    let report = folder.join("report.json");
    let output = Command::new(BINARY)
        .arg(folder.join("bench.toml"))
        .arg("--json")
        .arg(&report)
        .env("SHRUTI_BENCH_TEST_KEY", KEY)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        *keys.lock().unwrap(),
        [format!("Bearer {KEY}"), format!("Bearer {KEY}")]
    );

    assert!(stdout.contains("order for en: hosted"), "{stdout}");
    let written = std::fs::read_to_string(&report).unwrap();
    check_report(&written);
    let everything = format!("{stdout}{stderr}{written}");
    for secret in [KEY, "open", "close", "Close", "door is"] {
        assert!(!everything.contains(secret), "{secret} shown");
    }
}

/// The JSON report of the run above: one deletion, of a decisive word.
fn check_report(written: &str) {
    let json: serde_json::Value = serde_json::from_str(written).unwrap();
    let row = &json["rows"][0];
    assert_eq!(row["recogniser"], "hosted");
    assert_eq!(row["counts"]["deletions"], 1);
    assert_eq!(row["counts"]["decisiveDeletions"], 1);
    assert_eq!(row["wordErrorPermille"], 111, "1 error in 9 words");
    assert_eq!(row["decisiveDeletionPermille"], 500);
    assert_eq!(json["order"]["en"][0], "hosted");
}

// covers: REQ-BENCH-006
#[test]
fn check_starts_nothing_and_a_missing_key_is_named() {
    let folder = folder("check");
    write_clips(&folder);
    std::fs::write(folder.join("bench.toml"), manifest("http://127.0.0.1:9")).unwrap();
    let checked = Command::new(BINARY)
        .arg(folder.join("bench.toml"))
        .arg("--check")
        .env("SHRUTI_BENCH_TEST_KEY", KEY)
        .output()
        .unwrap();
    assert!(checked.status.success());
    let stdout = String::from_utf8(checked.stdout).unwrap();
    assert!(
        stdout.starts_with("manifest ok: 2 clips, recognisers hosted"),
        "{stdout}"
    );

    let missing = Command::new(BINARY)
        .arg(folder.join("bench.toml"))
        .env_remove("SHRUTI_BENCH_TEST_KEY")
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    let stderr = String::from_utf8(missing.stderr).unwrap();
    assert!(stderr.contains("recognisers.hosted: key_env: SHRUTI_BENCH_TEST_KEY is not set"));
}

// covers: REQ-BENCH-001, REQ-BENCH-008
#[test]
fn a_bad_manifest_is_refused_with_every_problem_and_no_transcript() {
    let folder = folder("bad");
    let text = manifest("http://127.0.0.1:9")
        .replace("language = \"en\"\nsaid", "language = \"fr\"\nsaid");
    std::fs::write(folder.join("bench.json.toml"), text).unwrap();
    let output = Command::new(BINARY)
        .arg(folder.join("bench.json.toml"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("clips[0].language"), "{stderr}");
    assert!(
        stderr.contains("clips[0].sound: cannot be read"),
        "{stderr}"
    );
    assert!(
        stderr.contains("clips[1].sound: cannot be read"),
        "{stderr}"
    );
    assert!(!stderr.contains("valve is"), "{stderr}");
    assert!(output.stdout.is_empty());
}
