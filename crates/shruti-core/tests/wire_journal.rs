//! The journal's bytes are a promise to every host that keeps them: a journal written by one
//! release must read back in the next. This file pins them.
//!
//! - A fixed dictation, driven the same way every time, must encode to the bytes in
//!   `tests/golden/fixed-dictation.journal`. A change that moves one byte fails here, so the
//!   change is made on purpose: with `SHRUTI_BLESS=1` the test writes the new bytes instead, and
//!   the diff shows what hosts will see. A change that is not a new `ENCODING_VERSION` must keep
//!   old journals readable.
//! - Journals written by shruti-core 0.1.0 (`tests/golden/journal-0.1.0-*.bin`, from seeded
//!   simulation worlds, seeds chosen so that every event kind is in one) must still decode, to
//!   the same bytes again, and rebuild. These files are never blessed: a release that cannot read
//!   them breaks every host that kept one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default
)]
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

use std::collections::VecDeque;
use std::path::PathBuf;

use shruti_core::*;

/// Samples per frame: 100 ms at 16 kHz.
const FRAME: usize = 1600;

/// The folder of the golden files.
fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

/// Compares bytes with a golden file, or writes them there under `SHRUTI_BLESS=1`.
fn compare_or_bless(name: &str, bytes: &[u8]) {
    let path = golden(name);
    if std::env::var_os("SHRUTI_BLESS").is_some() {
        std::fs::write(&path, bytes).unwrap();
        return;
    }
    let pinned = std::fs::read(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(
        pinned == bytes,
        "{name}: the encoding changed ({} bytes pinned, {} now). If on purpose, run with \
         SHRUTI_BLESS=1 and say so in CHANGELOG.md; a host's old journals must still read.",
        pinned.len(),
        bytes.len()
    );
}

/// English with two decisive words, one recogniser, two plain fields, no live words and no
/// placement: the core alone decides where words go, so nothing outside changes the bytes.
fn settings() -> Settings {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = vec!["no".to_owned(), "not".to_owned()];
    let mut draft = SettingsDraft::default();
    draft.language = "en".to_owned();
    draft.languages = vec![english];
    draft.recognisers = vec![RecogniserDraft::new("local")];
    draft.layout.fields = vec![FieldDraft::plain("notes"), FieldDraft::plain("findings")];
    draft.keeps_sound = false;
    draft.live_words = false;
    draft.placement = false;
    Settings::check(&draft).expect("fixed settings are valid")
}

/// A fixed dictation and the world that answers its wishes: heard texts in order; every other
/// wish fails as unavailable.
pub struct Fixed {
    pub dictation: Dictation,
    pub steps: Vec<Step>,
    texts: VecDeque<WishAnswer>,
}

impl Fixed {
    /// Steps once, then answers the wishes that step and the ones after it make.
    fn step(&mut self, at: u64, command: &Command) {
        let mut waiting = VecDeque::from([command.clone()]);
        while let Some(command) = waiting.pop_front() {
            let step = self.dictation.step(TimeMs(at), &command);
            for wish in &step.wishes {
                let (wish, answer) = match wish {
                    Wish::Hear(hear) => match self.texts.pop_front() {
                        Some(answer) => (hear.id, answer),
                        None => (hear.id, WishAnswer::Failed(WishFailed::Unavailable)),
                    },
                    Wish::ReadLive(live) => (live.id, WishAnswer::Failed(WishFailed::Unavailable)),
                    Wish::Place(place) => (place.id, WishAnswer::Failed(WishFailed::Unavailable)),
                    Wish::Forget(_) => continue,
                };
                waiting.push_back(Command::Result { wish, answer });
            }
            self.steps.push(step);
        }
    }

    /// Sends a part of `frames` frames of a fixed tone, then its cut.
    fn speak(&mut self, at: u64, part: u32, start: u64, frames: usize) {
        for index in 0..frames {
            let pcm = (0..FRAME)
                .map(|sample| ((sample as i16).wrapping_mul(31).wrapping_add(part as i16)) | 1)
                .collect();
            let frame = Frame {
                part: PartNo(part),
                part_start: SampleOffset(start),
                offset: Samples((index * FRAME) as u64),
                pcm,
            };
            self.step(at, &Command::Sound(frame));
        }
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples((frames * FRAME) as u64),
            voiced: true,
        };
        self.step(at, &cut);
    }
}

/// The fixed dictation: two parts heard, a focus between them, a pause, a stop, and ticks until
/// it finishes.
pub fn fixed_dictation() -> Fixed {
    let (dictation, first) = Dictation::start(settings(), TimeMs(0));
    let heard = |text: &str, confidence: u16| WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: Permille::new(confidence),
        provisional: false,
    };
    let timed = WishAnswer::HeardTimed {
        text: Spoken::new("no leak on the left".to_owned()),
        confidence: Permille::new(870),
        times: (0..5)
            .map(|word| WordTime {
                start_ms: word * 200,
                end_ms: word * 200 + 180,
            })
            .collect(),
        provisional: false,
    };
    let mut fixed = Fixed {
        dictation,
        steps: vec![first],
        texts: VecDeque::from([heard("valve two is closed", 910), timed]),
    };
    fixed.speak(100, 0, 0, 3);
    let focus = Focus {
        field: Some(FieldId("findings".to_owned())),
        row: 0,
        only: false,
    };
    fixed.step(900, &Command::Focus(focus));
    fixed.speak(1_200, 1, 8_000, 2);
    fixed.step(1_500, &Command::Pause);
    fixed.step(1_600, &Command::Unpause);
    fixed.step(
        2_000,
        &Command::Stop {
            next_part: PartNo(2),
        },
    );
    let mut at = 2_000;
    while !fixed.dictation.is_finished() && at < 600_000 {
        at += 1_000;
        fixed.step(at, &Command::Tick);
    }
    fixed
}

#[test]
fn the_fixed_dictation_encodes_to_its_golden_bytes() {
    let fixed = fixed_dictation();
    assert!(
        fixed.dictation.is_finished(),
        "the fixed dictation finishes"
    );
    assert!(
        fixed
            .steps
            .iter()
            .all(|step| !matches!(step.answer, Answer::Fault(_)))
    );
    let bytes = fixed.dictation.encoded().bytes().to_vec();
    compare_or_bless("fixed-dictation.journal", &bytes);
    let events = decode_events(&bytes).unwrap();
    assert!(
        events == fixed.dictation.events(),
        "reads back to the same events"
    );
}

#[test]
fn the_encoding_version_is_pinned() {
    // A new version makes every kept journal unreadable (`UnknownVersion`): a breaking change
    // for hosts, to be made only with a major release and a migration note.
    assert_eq!(ENCODING_VERSION, 5);
}

/// The journals written by 0.1.0.
fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut found: Vec<(String, Vec<u8>)> = std::fs::read_dir(golden(""))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("journal-0.1.0-") && name.ends_with(".bin")
        })
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap())
        })
        .collect();
    found.sort();
    found
}

#[test]
fn journals_written_by_0_1_0_still_decode_and_rebuild() {
    let fixtures = fixtures();
    assert!(fixtures.len() >= 3, "the 0.1.0 fixtures are there");
    let mut kinds = std::collections::BTreeSet::new();
    for (name, bytes) in fixtures {
        let events = decode_events(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut again = Encoder::new();
        again.list(&events);
        assert!(
            again.bytes() == bytes.as_slice(),
            "{name}: the same bytes again"
        );
        kinds.extend(events.iter().map(|event| event.kind.tag()));
        Durable::replay(&events).unwrap_or_else(|fault| panic!("{name}: {fault:?}"));
        let (rebuilt, step) = Dictation::rebuild(events, TimeMs(0))
            .unwrap_or_else(|fault| panic!("{name}: {fault:?}"));
        assert!(!matches!(step.answer, Answer::Fault(_)), "{name}: rebuilt");
        assert!(rebuilt.fault().is_none(), "{name}: no fault");
    }
    // Every event kind of 0.1.0 (tags 1 to 20) is in some fixture.
    for kind in 1..=20 {
        assert!(
            kinds.contains(&kind),
            "event kind {kind} is in the fixtures: {kinds:?}"
        );
    }
}
