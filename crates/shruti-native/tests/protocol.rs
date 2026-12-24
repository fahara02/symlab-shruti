//! The worker protocol: every message comes back as it went; broken bytes are a typed error,
//! never a panic; no sound or text shows in `Debug`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

use std::io::Cursor;

use shruti_core::{Permille, SampleRate, Spoken};
use shruti_native::protocol::*;
use shruti_native::wire::{WireError, read_message, write_message};

fn all_messages() -> Vec<Message> {
    let mut messages = jobs();
    messages.extend(answers());
    messages
}

fn jobs() -> Vec<Message> {
    vec![
        Message::Ready {
            engine: "moonshine".to_owned(),
            hears: true,
            detects: false,
        },
        Message::Hear(HearJob {
            id: 7,
            sample_rate: SampleRate(16_000),
            language: "en".to_owned(),
            words: vec!["engine".to_owned(), "পাশ".to_owned()],
            pcm: vec![0, 1, -1, i16::MAX, i16::MIN],
        }),
        Message::Detect(DetectJob {
            id: 9,
            sample_rate: SampleRate(8_000),
            pcm: vec![5; 100],
        }),
        Message::Stop,
    ]
}

fn answers() -> Vec<Message> {
    vec![
        Message::Heard {
            id: 7,
            text: Spoken::new("no water seen".to_owned()),
            confidence: Permille::new(870),
        },
        Message::Heard {
            id: 8,
            text: Spoken::new(String::new()),
            confidence: None,
        },
        Message::Speech {
            id: 9,
            spans: vec![SpeechSpan { start: 3, end: 40 }],
        },
        Message::Failed {
            id: 10,
            reason: JobFailure::Refused,
        },
        Message::Failed {
            id: 11,
            reason: JobFailure::Error,
        },
    ]
}

#[test]
fn every_message_comes_back_as_it_went() {
    for message in all_messages() {
        let bytes = encode(&message).unwrap();
        assert_eq!(decode(&bytes).unwrap(), message);
    }
}

#[test]
fn messages_follow_each_other_on_a_stream() {
    let mut stream = Vec::new();
    for message in all_messages() {
        write_message(&mut stream, &message).unwrap();
    }
    let mut input = Cursor::new(stream);
    for message in all_messages() {
        assert_eq!(read_message(&mut input).unwrap(), message);
    }
    assert!(matches!(read_message(&mut input), Err(WireError::Closed)));
}

#[test]
fn a_message_cut_anywhere_is_an_error() {
    for message in all_messages() {
        let bytes = encode(&message).unwrap();
        for length in 0..bytes.len() {
            assert!(
                decode(&bytes[..length]).is_err(),
                "{message:?} cut at {length}"
            );
            let mut input = Cursor::new(bytes[..length].to_vec());
            let read = read_message(&mut input);
            assert!(read.is_err(), "{message:?} cut at {length} on a stream");
        }
    }
}

#[test]
fn a_changed_byte_is_an_error_or_another_valid_message_never_a_panic() {
    for message in all_messages() {
        let bytes = encode(&message).unwrap();
        for index in 0..bytes.len() {
            for flip in [1_u8, 0x80, 0xFF] {
                let mut changed = bytes.clone();
                changed[index] ^= flip;
                if index >= HEADER_BYTES {
                    assert_eq!(decode(&changed), Err(ProtocolError::BadChecksum));
                } else {
                    let _any = decode(&changed);
                }
            }
        }
    }
}

#[test]
fn headers_are_checked_before_bodies() {
    let mut bytes = encode(&Message::Stop).unwrap();
    bytes[0] = b'X';
    assert_eq!(decode(&bytes), Err(ProtocolError::BadMagic));
    let mut bytes = encode(&Message::Stop).unwrap();
    bytes[2] = PROTOCOL_VERSION + 1;
    assert_eq!(
        decode(&bytes),
        Err(ProtocolError::BadVersion(PROTOCOL_VERSION + 1))
    );
    let mut bytes = encode(&Message::Stop).unwrap();
    bytes[3] = 200;
    assert_eq!(decode(&bytes), Err(ProtocolError::UnknownKind(200)));
    let mut bytes = encode(&Message::Stop).unwrap();
    bytes[4..8].copy_from_slice(&(BODY_BYTES_MAX + 1).to_le_bytes());
    assert_eq!(decode(&bytes), Err(ProtocolError::TooLong));
}

#[test]
fn a_lying_count_reserves_nothing() {
    // A hear job whose word count says four thousand million.
    let mut body = Vec::new();
    body.extend_from_slice(&1_u64.to_le_bytes());
    body.extend_from_slice(&16_000_u32.to_le_bytes());
    body.extend_from_slice(&2_u32.to_le_bytes());
    body.extend_from_slice(b"en");
    body.extend_from_slice(&u32::MAX.to_le_bytes());
    let header = Header {
        kind: 2,
        body_bytes: body.len() as u32,
        checksum: shruti_core::fnv1a(&body),
    };
    assert_eq!(read_body(header, &body), Err(ProtocolError::TooLong));
}

#[test]
fn random_bytes_never_panic() {
    let mut state: u64 = 0x5eed;
    for _ in 0..20_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let length = (state >> 59) as usize + 1;
        let mut bytes = Vec::with_capacity(HEADER_BYTES + length);
        bytes.extend_from_slice(&MAGIC);
        bytes.push(PROTOCOL_VERSION);
        for _ in 0..(HEADER_BYTES - 3 + length) {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            bytes.push((state >> 56) as u8);
        }
        let _any = decode(&bytes);
        let _streamed = read_message(&mut Cursor::new(bytes));
    }
}

#[test]
fn debug_shows_no_sound_words_or_text() {
    for message in all_messages() {
        let shown = format!("{message:?}");
        for secret in ["engine", "পাশ", "no water", "32767"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
