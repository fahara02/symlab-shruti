//! The journal: a dictation's events kept as bytes (`Dictation::encoded`) and read back with
//! `decode_events`. This file reads back the journals of seeded worlds and checks that they give
//! the same events, the same bytes again and the same durable state; that a cut journal is
//! `Truncated`; that damaged bytes and garbage never panic and, when they are read at all, are
//! the one canonical form of what they read as; and that long numbers, other versions, bytes
//! after the end and settings that fail the check are refused.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)]
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use std::collections::BTreeSet;

use shruti_core::*;
use support::rng::Rng;
use support::setup::*;
use support::world::World;

/// The journal of a list of events, as `Dictation::encoded` writes it.
fn encode(events: &[Event]) -> Vec<u8> {
    let mut out = Encoder::new();
    out.list(events);
    out.bytes().to_vec()
}

/// The finished dictation of a seeded world.
fn finished(seed: u64) -> Dictation {
    World::new(seed, 0).run_keeping().1
}

/// A number in its LEB128 form, written one byte longer than it needs.
fn overlong(value: u64) -> Vec<u8> {
    let mut out = Encoder::new();
    out.u64(value);
    let mut bytes = out.bytes()[1..].to_vec();
    *bytes.last_mut().unwrap() |= 0x80;
    bytes.push(0);
    bytes
}

/// A number in its LEB128 form.
fn number(value: u64) -> Vec<u8> {
    let mut out = Encoder::new();
    out.u64(value);
    out.bytes()[1..].to_vec()
}

/// Checks bytes that were read: they must be the one form of what they were read as.
fn read_back_exactly(bytes: &[u8], label: &str) -> Option<Vec<Event>> {
    match decode_events(bytes) {
        Ok(events) => {
            assert_eq!(encode(&events), bytes, "{label}: read bytes are canonical");
            Some(events)
        }
        Err(_) => None,
    }
}

// covers: REQ-SAME-005
#[test]
fn seeded_journals_read_back_to_the_same_events_and_bytes() {
    let mut kinds = BTreeSet::new();
    for seed in 0..80_u64 {
        let dictation = finished(seed);
        let bytes = dictation.encoded().bytes().to_vec();
        let events = decode_events(&bytes).unwrap_or_else(|error| panic!("seed {seed}: {error}"));
        assert!(events == dictation.events(), "seed {seed}: the same events");
        assert_eq!(encode(&events), bytes, "seed {seed}: the same bytes");
        kinds.extend(events.iter().map(|event| event.kind.tag()));
    }
    for kind in [1, 2, 3, 4, 5, 6, 13, 16, 17] {
        assert!(
            kinds.contains(&kind),
            "event kind {kind} was read back: {kinds:?}"
        );
    }
}

// covers: REQ-SAME-005, REQ-SAME-003
#[test]
fn a_journal_read_back_rebuilds_the_live_state() {
    for seed in 0..40_u64 {
        let dictation = finished(seed);
        let events = decode_events(dictation.encoded().bytes()).unwrap();
        let replayed = Durable::replay(&events).unwrap();
        assert!(&replayed == dictation.durable(), "seed {seed}: replayed");
        let (rebuilt, step) = Dictation::rebuild(events, TimeMs(0)).unwrap();
        assert!(!matches!(step.answer, Answer::Fault(_)), "seed {seed}");
        assert!(
            rebuilt.durable() == dictation.durable(),
            "seed {seed}: rebuilt"
        );
        assert!(
            rebuilt.board() == dictation.board(),
            "seed {seed}: the board"
        );
        assert!(
            rebuilt.settings() == dictation.settings(),
            "seed {seed}: settings"
        );
    }
}

// covers: REQ-SAME-005, REQ-SAME-003
#[test]
fn every_journal_on_the_way_reads_back_and_rebuilds_the_same_state() {
    let mut rebuilt = 0;
    for seed in 0..24_u64 {
        let dictation = finished(seed);
        let all = dictation.events();
        for count in 1..all.len() {
            let prefix = &all[..count];
            let events = decode_events(&encode(prefix)).unwrap();
            assert!(events == prefix, "seed {seed}: {count} events");
            let label = format!("seed {seed}: {count} events");
            match (
                Dictation::rebuild(events, TimeMs(0)),
                Dictation::rebuild(prefix.to_vec(), TimeMs(0)),
            ) {
                (Ok((read, read_step)), Ok((live, live_step))) => {
                    assert!(read.durable() == live.durable(), "{label}");
                    assert!(read.events() == live.events(), "{label}");
                    assert!(read_step == live_step, "{label}");
                    rebuilt += 1;
                }
                (Err(read), Err(live)) => assert_eq!(read, live, "{label}"),
                (read, live) => panic!("{label}: {:?} and {:?}", read.err(), live.err()),
            }
        }
    }
    assert!(rebuilt > 150, "enough journals were rebuilt: {rebuilt}");
}

// covers: REQ-SAME-005
#[test]
fn every_cut_journal_is_truncated_and_never_another_journal() {
    for seed in 0..6_u64 {
        let dictation = finished(seed);
        let bytes = dictation.encoded().bytes().to_vec();
        for length in 0..bytes.len() {
            match decode_events(&bytes[..length]) {
                Ok(events) => {
                    assert!(
                        dictation.events().starts_with(&events),
                        "seed {seed}: {length}"
                    );
                }
                Err(error) => assert_eq!(error, DecodeError::Truncated, "seed {seed}: {length}"),
            }
        }
        assert!(
            decode_events(&bytes).is_ok(),
            "seed {seed}: the whole journal"
        );
    }
}

// covers: REQ-SAME-005
#[test]
fn damaged_journals_never_panic_and_are_read_only_in_their_one_form() {
    let journals: Vec<Vec<u8>> = (0..8_u64)
        .map(|seed| finished(seed).encoded().bytes().to_vec())
        .collect();
    let mut rng = Rng::new(0x5eed);
    let mut read = 0;
    for round in 0..30_000_u32 {
        let mut bytes = rng.pick(&journals).clone();
        for _ in 0..rng.between(1, 3) {
            let at = rng.below(bytes.len() as u64) as usize;
            match rng.below(4) {
                0 => bytes[at] ^= 1 << rng.below(8),
                1 => bytes[at] = rng.below(256) as u8,
                2 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, rng.below(256) as u8),
            }
        }
        if read_back_exactly(&bytes, &format!("round {round}")).is_some() {
            read += 1;
        }
    }
    assert!(read < 30_000, "most damage is seen: {read} read");
}

// covers: REQ-SAME-005
#[test]
fn garbage_never_panics() {
    let mut rng = Rng::new(0x6a7b);
    let version = number(u64::from(ENCODING_VERSION));
    for round in 0..40_000_u32 {
        let length = rng.below(96) as usize;
        let mut bytes: Vec<u8> = (0..length).map(|_| rng.below(256) as u8).collect();
        if rng.chance(700) {
            let mut start = version.clone();
            start.push(rng.below(4) as u8);
            start.extend(bytes);
            bytes = start;
        }
        read_back_exactly(&bytes, &format!("garbage {round}"));
    }
}

// covers: REQ-SAME-005
#[test]
fn long_numbers_other_versions_and_trailing_bytes_are_refused() {
    let dictation = finished(3);
    let bytes = dictation.encoded().bytes().to_vec();
    let version = number(u64::from(ENCODING_VERSION));
    let rest = &bytes[version.len()..];

    let mut long_version = overlong(u64::from(ENCODING_VERSION));
    long_version.extend_from_slice(rest);
    assert_eq!(
        decode_events(&long_version),
        Err(DecodeError::Overlong { at: 0 })
    );

    let count = number(dictation.events().len() as u64);
    let mut long_count = version.clone();
    long_count.extend(overlong(dictation.events().len() as u64));
    long_count.extend_from_slice(&rest[count.len()..]);
    let at = version.len() as u64;
    assert_eq!(
        decode_events(&long_count),
        Err(DecodeError::Overlong { at })
    );

    let mut too_big = version.clone();
    too_big.extend([0xff; 10]);
    too_big.push(0x01);
    assert_eq!(decode_events(&too_big), Err(DecodeError::Overlong { at }));

    for other in [0, 1, 2, u64::from(ENCODING_VERSION) + 1] {
        let mut changed = number(other);
        changed.extend_from_slice(rest);
        assert_eq!(
            decode_events(&changed),
            Err(DecodeError::UnknownVersion { found: other })
        );
    }

    let mut trailing = bytes.clone();
    trailing.push(0);
    let at = bytes.len() as u64;
    assert_eq!(
        decode_events(&trailing),
        Err(DecodeError::TrailingBytes { at })
    );
    assert_eq!(decode_events(&[]), Err(DecodeError::Truncated));
}

/// The bytes before the first event's settings, and where the settings start.
fn before_settings(dictation: &Dictation) -> Vec<u8> {
    let first = &dictation.events()[0];
    assert!(matches!(first.kind, EventKind::Started(_)));
    let mut head = number(u64::from(ENCODING_VERSION));
    head.extend(number(dictation.events().len() as u64));
    head.extend(number(first.seq.0));
    head.extend(number(first.at.0));
    head.push(first.kind.tag());
    head
}

// covers: REQ-SAME-005
#[test]
fn settings_that_fail_the_check_are_refused() {
    let dictation = finished(5);
    let bytes = dictation.encoded().bytes().to_vec();
    let head = before_settings(&dictation);
    assert!(bytes.starts_with(&head));
    let at = head.len() as u64;
    let rate = number(u64::from(dictation.settings().sample_rate().0));
    assert!(bytes[head.len()..].starts_with(&rate));

    let mut slow = head.clone();
    slow.extend(number(1));
    slow.extend_from_slice(&bytes[head.len() + rate.len()..]);
    assert_eq!(decode_events(&slow), Err(DecodeError::BadSettings { at }));

    let name = |text: &str| {
        let mut out = number(text.len() as u64);
        out.extend_from_slice(text.as_bytes());
        out
    };
    let local = name("local");
    let place = bytes
        .windows(local.len())
        .position(|window| window == local.as_slice())
        .expect("the recogniser's name is in the journal");
    let mut twice = bytes.clone();
    twice[place..place + local.len()].copy_from_slice(&name("cloud"));
    assert_eq!(decode_events(&twice), Err(DecodeError::BadSettings { at }));

    let mut bad_tag = bytes.clone();
    bad_tag[head.len() - 1] = 99;
    let at = head.len() as u64 - 1;
    assert_eq!(decode_events(&bad_tag), Err(DecodeError::BadTag { at }));
}

// covers: REQ-SAME-005
#[test]
fn every_part_of_a_language_reads_back_even_with_equals_signs() {
    let settings = settings_with(|draft| {
        let english = &mut draft.languages[0];
        english.phantoms = vec!["thank you".to_owned()];
        english.number_words = vec![("eighteen".to_owned(), 18), ("a=b".to_owned(), 7)];
        english.number_joiners = vec!["and".to_owned()];
        english.decimal_points = vec!["point".to_owned()];
        english.units = vec![
            ("a=b".to_owned(), "c".to_owned()),
            ("a".to_owned(), "b=c".to_owned()),
            ("millimetres".to_owned(), "mm".to_owned()),
        ];
        english.commands = vec![("scratch that".to_owned(), VoiceCommand::UndoLast)];
        english.equivalents = vec![
            vec!["18".to_owned(), "eighteen".to_owned()],
            vec!["x=y".to_owned(), "x".to_owned()],
        ];
        draft.languages[1].commands = vec![("বাদ".to_owned(), VoiceCommand::UndoLast)];
    });
    let (dictation, _) = Dictation::start(settings, TimeMs(7));
    let bytes = dictation.encoded().bytes().to_vec();
    let events = decode_events(&bytes).unwrap();
    assert!(events == dictation.events());
    assert_eq!(encode(&events), bytes);
    let EventKind::Started(read) = &events[0].kind else {
        panic!("the first event starts the dictation");
    };
    let english = read.language("en").unwrap();
    assert_eq!(english.unit("a=b"), Some("c"));
    assert_eq!(english.unit("a"), Some("b=c"));
    assert_eq!(english.number_value("a=b"), Some(7));
    assert_eq!(
        english.command("Scratch that"),
        Some(VoiceCommand::UndoLast)
    );
    assert_eq!(english.compared_form("x"), english.compared_form("x=y"));
    assert!(read.language("bn").unwrap().command("বাদ").is_some());
}

// covers: REQ-SAME-005
#[test]
fn every_placement_fault_reads_back_and_no_other_tag_does() {
    let mut read = 0;
    for tag in 0..=u8::MAX {
        let bytes = [tag];
        let mut input = Decoder::new(&bytes);
        match PlacementFault::decode(&mut input) {
            Ok(fault) => {
                let mut out = Encoder::new();
                fault.encode(&mut out);
                assert_eq!(&out.bytes()[1..], &bytes, "tag {tag}");
                read += 1;
            }
            Err(error) => assert_eq!(error, DecodeError::BadTag { at: 0 }, "tag {tag}"),
        }
    }
    assert_eq!(read, 15);
}
