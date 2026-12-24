//! The binary's worlds give each dictation's id to its HTTP recognisers, so every hearing the
//! server sends carries `Idempotency-Key: <hash of the dictation id>-<request key>`; the id
//! itself never leaves the server.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use shruti_hear::HttpSettings;
use shruti_serve::Metrics;
use shruti_serve::worlds::{ConfigWorlds, Maker, idempotency_name};
use shruti_server::contract::fixture::{AccessList, PROFILE, hub_settings, say};
use shruti_server::{Caller, CountingIds, Hub, HubParts, Role};

/// A transcription server that answers every request with the same text and notes each
/// request's `Idempotency-Key`.
fn fake_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let keys = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&keys);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0_usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if let Some(key) = lower.strip_prefix("idempotency-key:") {
                    noted.lock().unwrap().push(key.trim().to_owned());
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let answer = r#"{"text":"valve two is closed"}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{answer}",
                answer.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    (address, keys)
}

// covers: REQ-SERVER-019, REQ-SERVE-031
#[test]
fn every_hearing_carries_a_hash_of_the_dictations_id_as_its_idempotency_key() {
    let (address, keys) = fake_server();
    let settings = HttpSettings::new(&address, "test-model").unwrap();
    let mut makers = BTreeMap::new();
    makers.insert("local".to_owned(), (Maker::Http(settings), false));
    let worlds = ConfigWorlds::new(makers, Vec::new(), Arc::new(Metrics::new()));
    let access = AccessList::default();
    access.allow("speaker", Role::Speaker);
    let mut parts = HubParts::new(
        hub_settings(),
        Box::new(worlds),
        Box::new(CountingIds::new("dictation")),
    );
    parts.authorise = Arc::new(access);
    let (hub, _recovery) = Hub::start(parts).unwrap();
    let speaker = hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    say(&speaker, 0).unwrap();
    say(&speaker, 1).unwrap();
    let keys = keys.lock().unwrap().clone();
    assert_eq!(keys.len(), 2, "{keys:?}");
    let id = speaker.dictation().as_str().to_ascii_lowercase();
    let prefix = format!("{}-", idempotency_name(speaker.dictation()));
    assert!(keys.iter().all(|key| key.starts_with(&prefix)), "{keys:?}");
    assert!(keys.iter().all(|key| !key.contains(&id)), "{keys:?}");
    assert_ne!(keys[0], keys[1], "each hearing has its own key");
}
