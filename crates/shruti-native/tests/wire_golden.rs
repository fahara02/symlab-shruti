//! The worker protocol's bytes are a promise between a host and a worker built from another
//! release: this file pins one message of every kind in `tests/golden/protocol.hex`, one line per
//! message, `name hex`. A change that moves a byte fails here; if it is on purpose, bump
//! `PROTOCOL_VERSION`, run with `SHRUTI_BLESS=1` and say so in CHANGELOG.md.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]
#![allow(clippy::indexing_slicing, missing_docs, unused_results)]

use std::fmt::Write as _;
use std::path::PathBuf;

use shruti_core::{Permille, SampleRate, Spoken};
use shruti_native::protocol::{
    DetectJob, HearJob, JobFailure, Message, PROTOCOL_VERSION, SpeechSpan, decode, encode,
};

/// One message of every kind, named.
fn messages() -> Vec<(&'static str, Message)> {
    vec![
        (
            "ready",
            Message::Ready {
                engine: "sherpa".to_owned(),
                hears: true,
                detects: false,
            },
        ),
        (
            "hear",
            Message::Hear(HearJob {
                id: 7,
                sample_rate: SampleRate(16_000),
                language: "en".to_owned(),
                words: vec!["valve".to_owned(), "আলো".to_owned()],
                pcm: vec![0, 1, -1, i16::MAX, i16::MIN],
            }),
        ),
        (
            "heard",
            Message::Heard {
                id: 7,
                text: Spoken::new("valve two is closed".to_owned()),
                confidence: Permille::new(910),
            },
        ),
        (
            "heard-without-confidence",
            Message::Heard {
                id: 8,
                text: Spoken::new(String::new()),
                confidence: None,
            },
        ),
        (
            "detect",
            Message::Detect(DetectJob {
                id: 9,
                sample_rate: SampleRate(8_000),
                pcm: vec![5; 4],
            }),
        ),
        (
            "speech",
            Message::Speech {
                id: 9,
                spans: vec![
                    SpeechSpan { start: 0, end: 800 },
                    SpeechSpan {
                        start: 1_200,
                        end: 4_000,
                    },
                ],
            },
        ),
        (
            "failed-refused",
            Message::Failed {
                id: 10,
                reason: JobFailure::Refused,
            },
        ),
        (
            "failed-error",
            Message::Failed {
                id: 11,
                reason: JobFailure::Error,
            },
        ),
        ("stop", Message::Stop),
    ]
}

#[test]
fn every_message_has_its_golden_bytes() {
    assert_eq!(
        PROTOCOL_VERSION, 1,
        "a new version is a breaking change for workers"
    );
    let mut shown = String::new();
    for (name, message) in messages() {
        let bytes = encode(&message).unwrap();
        assert!(decode(&bytes).unwrap() == message, "{name} reads back");
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        writeln!(shown, "{name} {hex}").unwrap();
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/protocol.hex");
    if std::env::var_os("SHRUTI_BLESS").is_some() {
        std::fs::write(&path, &shown).unwrap();
        return;
    }
    let pinned = std::fs::read_to_string(&path).unwrap();
    let pinned: Vec<&str> = pinned.lines().map(str::trim).collect();
    let now: Vec<&str> = shown.lines().collect();
    assert_eq!(pinned, now, "the worker protocol's bytes changed");
}
