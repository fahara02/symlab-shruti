//! The JSON shapes are a promise to every host and client: the WebAssembly package and the
//! server's JSON transports send them, and hosts match on their `kind` tags and keys. This file
//! pins them with golden files in `tests/golden/`, compared as JSON values (so line endings and
//! spacing do not matter, but every key, tag and number does).
//!
//! - `fixed-dictation.json`: the settings, every step, the events, the board, the history and the
//!   readiness of one fixed dictation.
//! - `commands.json`: every command and every answer to a wish, which must also read back.
//! - `journal-0.1.0-events.json`: the events of the journals written by shruti-core 0.1.0
//!   (`crates/shruti-core/tests/golden/`), as JSON.
//!
//! A change that moves a shape fails here. If it is on purpose, `SHRUTI_BLESS=1` writes the new
//! files, and the diff shows what hosts will see; a removed key or renamed tag breaks them.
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

use serde_json::{Value, json};
use shruti_core::*;
use shruti_json::command::read_answer;
use shruti_json::{
    board_json, command_json, event_json, history_json, problems_json, read_command,
    readiness_json, settings_json, step_json, wish_answer_json,
};

/// Samples per frame: 100 ms at 16 kHz.
const FRAME: usize = 1600;

/// A golden file of this crate.
fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

/// Compares a value with a golden file, or writes it there under `SHRUTI_BLESS=1`.
fn compare_or_bless(name: &str, value: &Value) {
    let path = golden(name);
    if std::env::var_os("SHRUTI_BLESS").is_some() {
        let mut text = serde_json::to_string_pretty(value).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    let pinned: Value = serde_json::from_str(&text).unwrap();
    if pinned != *value {
        let now = serde_json::to_string_pretty(value).unwrap();
        panic!(
            "{name}: a JSON shape changed. If on purpose, run with SHRUTI_BLESS=1 and say so in \
             CHANGELOG.md; hosts match on these keys and tags. Now:\n{now}"
        );
    }
}

/// English with two decisive words, one recogniser, two plain fields, no live words and no
/// placement: the same settings as shruti-core's `wire_journal` test.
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

/// A fixed dictation and the world that answers its wishes.
struct Fixed {
    dictation: Dictation,
    steps: Vec<Step>,
    texts: VecDeque<WishAnswer>,
}

impl Fixed {
    /// Steps once, then answers the wishes that step and the ones after it make.
    fn step(&mut self, at: u64, command: &Command) {
        let mut waiting = VecDeque::from([command.clone()]);
        while let Some(command) = waiting.pop_front() {
            let step = self.dictation.step(TimeMs(at), &command);
            for wish in &step.wishes {
                let unavailable = WishAnswer::Failed(WishFailed::Unavailable);
                let (wish, answer) = match wish {
                    Wish::Hear(hear) => (hear.id, self.texts.pop_front().unwrap_or(unavailable)),
                    Wish::ReadLive(live) => (live.id, unavailable),
                    Wish::Place(place) => (place.id, unavailable),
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

/// The fixed dictation of shruti-core's `wire_journal` test, step for step.
fn fixed_dictation() -> Fixed {
    let (dictation, first) = Dictation::start(settings(), TimeMs(0));
    let heard = WishAnswer::Heard {
        text: Spoken::new("valve two is closed".to_owned()),
        confidence: Permille::new(910),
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
        texts: VecDeque::from([heard, timed]),
    };
    fixed.speak(100, 0, 0, 3);
    fixed.step(900, &Command::Focus(findings()));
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

/// The focus on the second field.
fn findings() -> Focus {
    Focus {
        field: Some(FieldId("findings".to_owned())),
        row: 0,
        only: false,
    }
}

#[test]
fn the_fixed_dictation_has_its_golden_json() {
    let fixed = fixed_dictation();
    let dictation = &fixed.dictation;
    let events = dictation.events();
    let shown = json!({
        "settings": settings_json(dictation.settings()),
        "steps": fixed.steps.iter().map(step_json).collect::<Vec<_>>(),
        "events": events.iter().map(event_json).collect::<Vec<_>>(),
        "board": board_json(dictation.board(), &dictation.durable().focus),
        "history": history_json(&history(events)),
        "readiness": readiness_json(&dictation.readiness()),
    });
    compare_or_bless("fixed-dictation.json", &shown);
}

/// One of every command.
fn commands() -> Vec<Command> {
    let frame = Frame {
        part: PartNo(3),
        part_start: SampleOffset(48_000),
        offset: Samples(1_600),
        pcm: vec![0, 1, -1, i16::MAX, i16::MIN],
    };
    let answer = WishAnswer::Failed(WishFailed::Refused);
    vec![
        Command::Sound(frame),
        Command::Cut {
            part: PartNo(3),
            part_start: SampleOffset(48_000),
            length: Samples(16_000),
            voiced: true,
        },
        Command::Discard { part: PartNo(3) },
        Command::Pause,
        Command::Unpause,
        Command::Language {
            code: "bn".to_owned(),
        },
        Command::Focus(findings()),
        Command::Focus(Focus::default()),
        Command::Undo { part: None },
        Command::Undo {
            part: Some(PartNo(2)),
        },
        Command::Answer {
            question: QuestionId(4),
            reply: Reply::Choose(1),
        },
        Command::Answer {
            question: QuestionId(5),
            reply: Reply::Typed(Spoken::new("typed words".to_owned())),
        },
        Command::Answer {
            question: QuestionId(6),
            reply: Reply::Dismiss,
        },
        Command::Edited {
            items: vec![ItemId(1), ItemId(2)],
        },
        Command::LateText {
            part: PartNo(3),
            text: Spoken::new("the late words".to_owned()),
        },
        Command::Stop {
            next_part: PartNo(4),
        },
        Command::Tick,
        Command::Result {
            wish: WishId {
                epoch: Epoch(1),
                number: 7,
            },
            answer,
        },
    ]
}

/// One of every answer to a wish.
fn answers() -> Vec<WishAnswer> {
    let notes = FieldId("notes".to_owned());
    let span = Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start: 0, end: 2 },
    };
    let proposal = Proposal {
        items: vec![
            ProposedItem {
                keep: None,
                place: Place::Field {
                    field: notes,
                    row: 0,
                },
                certainty: Certainty::Certain,
                spans: vec![span],
            },
            ProposedItem {
                keep: Some(ItemId(3)),
                place: Place::NotPlaced,
                certainty: Certainty::ToConfirm,
                spans: Vec::new(),
            },
            ProposedItem {
                keep: None,
                place: Place::Instruction,
                certainty: Certainty::Certain,
                spans: Vec::new(),
            },
        ],
        forms: Vec::new(),
    };
    vec![
        WishAnswer::Heard {
            text: Spoken::new("valve two".to_owned()),
            confidence: Permille::new(1000),
            provisional: true,
        },
        WishAnswer::HeardTimed {
            text: Spoken::new("valve two".to_owned()),
            confidence: None,
            times: vec![
                WordTime {
                    start_ms: 0,
                    end_ms: 300,
                },
                WordTime {
                    start_ms: 320,
                    end_ms: 640,
                },
            ],
            provisional: false,
        },
        WishAnswer::Live {
            text: Spoken::new("valve".to_owned()),
        },
        WishAnswer::Placed(proposal),
        WishAnswer::Failed(WishFailed::Error),
        WishAnswer::Failed(WishFailed::Refused),
        WishAnswer::Failed(WishFailed::Unavailable),
    ]
}

#[test]
fn every_command_and_answer_has_its_golden_json_and_reads_back() {
    let commands = commands();
    let answers = answers();
    for command in &commands {
        let written = command_json(command);
        let read = read_command(&written, "command").unwrap_or_else(|problem| {
            panic!("{written}: {problem:?}");
        });
        assert_eq!(&read, command, "{written} reads back");
    }
    for answer in &answers {
        let written = wish_answer_json(answer);
        let read = read_answer(&written, "answer").unwrap_or_else(|problem| {
            panic!("{written}: {problem:?}");
        });
        assert_eq!(&read, answer, "{written} reads back");
    }
    let shown = json!({
        "commands": commands.iter().map(command_json).collect::<Vec<_>>(),
        "answers": answers.iter().map(wish_answer_json).collect::<Vec<_>>(),
    });
    compare_or_bless("commands.json", &shown);
}

#[test]
fn settings_problems_have_their_golden_json() {
    let mut draft = SettingsDraft::default();
    draft.language = "xx".to_owned();
    draft.layout.fields = vec![FieldDraft::plain("notes"), FieldDraft::plain("notes")];
    let problems = Settings::check(&draft).expect_err("these settings are wrong");
    compare_or_bless("settings-problems.json", &problems_json(&problems));
}

#[test]
fn journals_written_by_0_1_0_have_their_golden_json() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../shruti-core/tests/golden");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("journal-0.1.0-") && name.ends_with(".bin"))
        .collect();
    names.sort();
    assert!(names.len() >= 3, "the 0.1.0 fixtures are there");
    let mut shown = serde_json::Map::new();
    for name in names {
        let bytes = std::fs::read(folder.join(&name)).unwrap();
        let events = decode_events(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        let events: Vec<Value> = events.iter().map(event_json).collect();
        shown.insert(name, Value::Array(events));
    }
    compare_or_bless("journal-0.1.0-events.json", &Value::Object(shown));
}
