//! Guarantee 12, Leaves nothing behind: sound is released once its part is done, and no error
//! or debug text holds sound or heard words. This file attacks it with a marked word in heard
//! text, live words, second hearings, typed answers and hostile answers, searched for in the
//! debug text of every step and every value the core hands out; with marked samples in frames
//! and clips; and with the sound kept, counted after every kind of ending.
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

#[path = "../support/mod.rs"]
mod support;

use std::sync::Arc;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// The marked word. It is in no setting, so it can only come from heard or typed text.
const MARK: &str = "zebrafinch";

/// A marked sample value.
const MARKED_SAMPLE: i16 = 31_337;

/// Samples in every part: two seconds.
const LENGTH: usize = 32_000;

/// A dictation whose every step's debug text is searched for the mark.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    debug: Vec<String>,
    place: Option<PlaceWish>,
}

impl Run {
    fn new(change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(change);
        let mut observer = Observer::new("nothing behind".to_owned());
        observer.see(&dictation, &step, true);
        let mut run = Run {
            dictation,
            now: 0,
            observer,
            debug: Vec::new(),
            place: None,
        };
        run.search(&step);
        run
    }

    fn search(&mut self, step: &Step) {
        let text = format!("{step:?}");
        assert!(
            !text.contains(MARK),
            "a step's debug shows heard words: {text}"
        );
        assert!(
            !text.contains(&MARKED_SAMPLE.to_string()),
            "a step's debug shows sound"
        );
        for piece in [
            format!("{:?}", step.answer),
            format!("{:?}", step.failures),
            format!("{:?}", step.events),
            format!("{:?}", step.wishes),
            format!("{:?}", step.live),
            format!("{:?}", step.notes),
        ] {
            assert!(!piece.contains(MARK), "{piece}");
        }
        self.debug.push(text);
    }

    fn step(&mut self, command: &Command) -> Step {
        let text = format!("{command:?}");
        assert!(
            !text.contains(MARK),
            "a command's debug shows heard words: {text}"
        );
        assert!(
            !text.contains(&MARKED_SAMPLE.to_string()),
            "a command's debug shows sound"
        );
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        self.search(&step);
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
            self.place = Some(wish);
        }
        if let Ok(tally) = self.dictation.tally() {
            assert!(!format!("{tally:?}").contains(MARK));
        }
        for event in self.dictation.events() {
            assert!(!format!("{event:?}").contains(MARK));
        }
        step
    }

    fn wait(&mut self, ms: u64) -> Step {
        self.now += ms;
        self.step(&Command::Tick)
    }

    /// Sends a part with marked samples, answering live wishes with marked words on the way.
    fn speak(&mut self, part: u32) -> Vec<HearWish> {
        let start = u64::from(part) * 100_000;
        let mut steps = Vec::new();
        for mut frame in frames(part, start, LENGTH) {
            frame.pcm[0] = MARKED_SAMPLE;
            let step = self.step(&Command::Sound(frame));
            self.answer_live(&step);
            steps.push(step);
        }
        steps.push(self.step(&Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(LENGTH as u64),
            voiced: true,
        }));
        hear_wishes(&steps)
    }

    fn answer_live(&mut self, step: &Step) {
        for wish in &step.wishes {
            if let Wish::ReadLive(live) = wish {
                let answer = WishAnswer::Live {
                    text: Spoken::new(format!("live {MARK} words")),
                };
                let live_step = self.step(&Command::Result {
                    wish: live.id,
                    answer,
                });
                assert!(
                    live_step
                        .live
                        .iter()
                        .any(|w| w.moving.as_str().contains(MARK)
                            || w.settled.as_str().contains(MARK)),
                    "the live words themselves are there to read"
                );
            }
        }
    }

    fn hear(&mut self, wish: WishId, text: &str) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: Permille::new(900),
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }
}

// covers: REQ-PRIV-001
#[test]
fn debug_of_heard_text_clips_and_frames_shows_lengths_only() {
    let spoken = Spoken::new(format!("the {MARK} sang"));
    assert_eq!(format!("{spoken:?}"), "Spoken(19 chars)");
    let samples: Arc<[i16]> = vec![MARKED_SAMPLE; 5].into();
    let clip = Clip::new(samples);
    assert_eq!(format!("{clip:?}"), "Clip(5 samples)");
    let frame = Frame {
        part: PartNo(3),
        part_start: SampleOffset(7),
        offset: Samples(0),
        pcm: vec![MARKED_SAMPLE; 4],
    };
    let text = format!("{frame:?} {frame:#?}");
    assert!(!text.contains(&MARKED_SAMPLE.to_string()), "{text}");
    assert!(text.contains('4'), "the frame's length is shown");
    let words = LiveWords {
        part: PartNo(0),
        settled: spoken.clone(),
        moving: spoken.clone(),
    };
    let item = Item {
        id: ItemId(1),
        owner: Owner::Engine,
        place: Place::NotPlaced,
        certainty: Certainty::Certain,
        spans: vec![],
        text: spoken.clone(),
        forms: Vec::new(),
        disputes: Vec::new(),
    };
    let answer = WishAnswer::Heard {
        text: spoken.clone(),
        confidence: None,
        provisional: false,
    };
    let reply = Reply::Typed(spoken);
    for text in [
        format!("{words:?}"),
        format!("{item:#?}"),
        format!("{answer:?}"),
        format!("{reply:?}"),
    ] {
        assert!(!text.contains(MARK), "{text}");
    }
}

// covers: REQ-PRIV-002, REQ-PRIV-001
#[test]
fn heard_words_never_appear_in_the_debug_of_any_step() {
    let mut run = Run::new(|draft| {
        draft.second_hearing = true;
        draft.live_words = true;
        draft.low_confidence_permille = 950;
    });
    // A phrase with a dispute: the marked word is in the phrase, the question and its options.
    let wishes = run.speak(0);
    assert_eq!(wishes.len(), 2);
    run.hear(wishes[0].id, &format!("the left {MARK}"));
    run.hear(wishes[1].id, &format!("the right {MARK}"));
    // Hostile answers carrying the mark, refused for their script, control characters, length.
    let wishes = run.speak(1);
    run.hear(wishes[0].id, &format!("{MARK} привет мир как дела"));
    run.hear(wishes[1].id, &format!("{MARK}\u{0007}"));
    let wishes = run.speak(2);
    run.hear(wishes[0].id, &format!("{MARK} ").repeat(400));
    run.hear(wishes[1].id, &format!("{MARK} {MARK}"));
    // A typed answer with the mark.
    let question = *run.dictation.board().questions.keys().next().unwrap();
    run.step(&Command::Answer {
        question,
        reply: Reply::Typed(Spoken::new(format!("typed {MARK}"))),
    });
    // Placements: stale, refused, accepted, failed.
    for answer in ["doubled", "doubled", "undo", "all", "edit", "failed"] {
        if answer == "undo" {
            run.step(&Command::Undo { part: None });
            continue;
        }
        if answer == "edit" {
            let items = run
                .dictation
                .board()
                .items
                .iter()
                .map(|item| item.id)
                .collect();
            run.step(&Command::Edited { items });
            continue;
        }
        let wish = run.place.take().expect("a placement is awaited");
        let mut proposal = place_everything(run.dictation.board());
        if answer == "doubled" {
            let first = proposal.items[0].clone();
            proposal.items.push(first);
        }
        let answer = if answer == "failed" {
            WishAnswer::Failed(WishFailed::Error)
        } else {
            WishAnswer::Placed(proposal)
        };
        let step = run.step(&Command::Result {
            wish: wish.id,
            answer,
        });
        assert!(!step.failures.is_empty() || !step.events.is_empty());
    }
    run.step(&Command::Stop {
        next_part: PartNo(3),
    });
    for _ in 0..5 {
        run.wait(10_000);
    }
    // A rebuild from the events, as after a crash.
    let (rebuilt, step) = Dictation::rebuild(run.dictation.events().to_vec(), TimeMs(1)).unwrap();
    run.search(&step);
    assert!(!format!("{:?}", rebuilt.events()).contains(MARK));
    assert!(!format!("{:?}", rebuilt.tally()).contains(MARK));
    let all = run.debug.join("\n");
    assert!(all.contains("Spoken("), "heard text went through the steps");
    let heard: Vec<String> = phrases(&run.dictation)
        .iter()
        .map(|p| p.text.as_str().to_owned())
        .collect();
    assert!(
        heard.iter().any(|text| text.contains(MARK)),
        "the mark was heard"
    );
}

/// Placements answered to their real wishes, with the mark in the heard words.
// covers: REQ-PRIV-002
#[test]
fn placements_and_their_refusals_show_no_heard_words() {
    let mut run = Run::new(|draft| draft.live_words = false);
    let wishes = run.speak(0);
    let step = run.hear(wishes[0].id, &format!("a {MARK} b"));
    let wish = place_wishes(std::slice::from_ref(&step))[0].id;
    let mut proposal = place_everything(run.dictation.board());
    let doubled = proposal.items[0].spans[0];
    proposal.items[0].spans.push(doubled);
    let refused = run.step(&Command::Result {
        wish,
        answer: WishAnswer::Placed(proposal),
    });
    assert!(!refused.failures.is_empty());
    let retry = run
        .place
        .clone()
        .expect("a refused placement is asked once more");
    assert_eq!(retry.refused, Some(PlacementFault::WordTwice));
    let wishes = run.speak(1);
    run.hear(wishes[0].id, MARK);
    let wish = run.place.take().expect("the retry is still awaited").id;
    let taken = run.step(&Command::Result {
        wish,
        answer: WishAnswer::Placed(place_everything(run.dictation.board())),
    });
    assert!(
        taken
            .events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Placed(_)))
    );
    let item = run.dictation.board().items.iter().next().cloned().unwrap();
    assert!(
        item.text.as_str().contains(MARK),
        "the item holds the word for the host"
    );
    assert!(!format!("{item:?}").contains(MARK));
}

// covers: REQ-PRIV-002
#[test]
fn settings_problems_and_faults_show_no_private_names() {
    let mut draft = draft();
    draft.layout.fields.push(FieldDraft::plain(MARK));
    draft.layout.fields.push(FieldDraft::plain(MARK));
    let mut recogniser = RecogniserDraft::new(MARK);
    recogniser.languages = vec![MARK.to_owned()];
    draft.recognisers.push(recogniser.clone());
    draft.recognisers.push(recogniser);
    draft.language = MARK.to_owned();
    let problems = Settings::check(&draft).unwrap_err();
    assert!(!problems.is_empty());
    let text = format!("{problems:?} {problems:#?}");
    assert!(!text.contains(MARK), "{text}");
    let fault = Dictation::rebuild(Vec::new(), TimeMs(0)).unwrap_err();
    assert!(!format!("{fault:?}").contains(MARK));
    let refusals = [
        Refused::Conflict { rule: "one stop" },
        Refused::OverLimit {
            limit: "events_max",
        },
    ];
    assert!(!format!("{refusals:?}").contains(MARK));
}

// covers: REQ-PRIV-002
#[test]
fn debug_of_the_dictation_and_its_board_shows_no_heard_words() {
    let mut run = Run::new(|draft| draft.live_words = false);
    let wishes = run.speak(0);
    run.hear(wishes[0].id, &format!("a {MARK} b"));
    let mut frame = frames(1, 100_000, 3_200).remove(0);
    frame.pcm[0] = MARKED_SAMPLE;
    run.step(&Command::Sound(frame));
    for text in [
        format!("{:?}", run.dictation.board()),
        format!("{:?}", run.dictation.durable()),
        format!("{:?}", run.dictation),
    ] {
        assert!(!text.contains(MARK), "heard words in debug text");
        assert!(
            !text.contains(&MARKED_SAMPLE.to_string()),
            "sound in debug text"
        );
    }
}

// covers: REQ-PRIV-003
#[test]
fn a_parts_sound_is_released_once_it_is_heard() {
    let mut run = Run::new(|draft| draft.live_words = false);
    assert_eq!(run.dictation.kept_sound(), Samples(0));
    let mut sent = frames(0, 0, LENGTH);
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(LENGTH as u64),
        voiced: true,
    };
    for frame in sent.drain(..5) {
        run.step(&Command::Sound(frame));
    }
    assert!(
        run.dictation.kept_sound().0 >= 5 * FRAME as u64,
        "sound is kept while open"
    );
    for frame in sent {
        run.step(&Command::Sound(frame));
    }
    let step = run.step(&cut);
    let wishes = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(wishes.len(), 1);
    assert!(
        run.dictation.kept_sound().0 > 0,
        "held while the part is being heard, so the next recogniser can be asked"
    );
    run.hear(wishes[0].id, "fine");
    assert_eq!(
        run.dictation.kept_sound(),
        Samples(0),
        "released once the part is heard"
    );
}

// covers: REQ-PRIV-003
#[test]
fn sound_of_a_part_with_a_hole_is_released_after_its_wait() {
    let mut run = Run::new(|draft| draft.live_words = false);
    let mut sent = frames(0, 0, LENGTH);
    sent.remove(3);
    for frame in sent {
        run.step(&Command::Sound(frame));
    }
    run.step(&Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(LENGTH as u64),
        voiced: true,
    });
    assert!(run.dictation.kept_sound().0 > 0, "the hole is waited for");
    let step = run.wait(1_600);
    let wishes = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(wishes.len(), 1, "the part is heard with its hole");
    run.hear(wishes[0].id, "fine");
    assert_eq!(run.dictation.kept_sound(), Samples(0));
}

// covers: REQ-PRIV-003
#[test]
fn sound_of_a_discarded_or_paused_part_is_released() {
    let mut run = Run::new(|draft| draft.live_words = false);
    for frame in frames(0, 0, 8_000) {
        run.step(&Command::Sound(frame));
    }
    run.step(&Command::Discard { part: PartNo(0) });
    assert_eq!(run.dictation.kept_sound(), Samples(0));
    for frame in frames(1, 100_000, 8_000) {
        run.step(&Command::Sound(frame));
    }
    assert!(run.dictation.kept_sound().0 > 0);
    let step = run.step(&Command::Pause);
    let wishes = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(wishes.len(), 1, "pause cuts the part and has it heard");
    let failed = WishAnswer::Failed(WishFailed::Error);
    let step = run.step(&Command::Result {
        wish: wishes[0].id,
        answer: failed,
    });
    let fallback = hear_wishes(std::slice::from_ref(&step));
    assert!(run.dictation.kept_sound().0 > 0, "kept for the fallback");
    run.hear(fallback[0].id, "fine");
    assert_eq!(
        run.dictation.kept_sound(),
        Samples(0),
        "released once heard"
    );
}

// covers: REQ-PRIV-003
#[test]
fn a_finished_dictation_holds_no_sound() {
    for second in [false, true] {
        let mut run = Run::new(|draft| {
            draft.live_words = false;
            draft.second_hearing = second;
        });
        let wishes = run.speak(0);
        for frame in frames(1, 100_000, 8_000).into_iter().take(3) {
            run.step(&Command::Sound(frame));
        }
        run.step(&Command::Stop {
            next_part: PartNo(2),
        });
        for wish in wishes {
            run.hear(wish.id, "fine");
        }
        for _ in 0..10 {
            if run.dictation.is_finished() {
                break;
            }
            let step = run.wait(7_000);
            for wish in hear_wishes(std::slice::from_ref(&step)) {
                run.hear(wish.id, "fine");
            }
        }
        assert!(run.dictation.is_finished());
        assert_eq!(run.dictation.kept_sound(), Samples(0));
    }
}

// covers: REQ-PRIV-003
#[test]
fn seeded_dictations_hold_no_sound_once_finished() {
    for seed in 0..200_u64 {
        let mut rng = Rng::new(seed);
        let label = format!("seed {seed}");
        let (mut dictation, _) = start_with(|draft| {
            draft.live_words = false;
            draft.second_hearing = rng.chance(500);
            draft.keeps_sound = false;
            draft.placement = false;
        });
        let mut now = 0;
        let parts = rng.between(1, 6) as u32;
        let mut wishes = Vec::new();
        for part in 0..parts {
            let start = u64::from(part) * 100_000;
            let length = rng.between(1, 20) as usize * 1_000;
            for frame in frames(part, start, length) {
                if rng.chance(900) {
                    now += 10;
                    let step = dictation.step(TimeMs(now), &Command::Sound(frame));
                    wishes.extend(hear_wishes(&[step]));
                }
            }
            match rng.below(4) {
                0 => {}
                1 => {
                    now += 10;
                    dictation.step(TimeMs(now), &Command::Discard { part: PartNo(part) });
                }
                _ => {
                    now += 10;
                    let cut = Command::Cut {
                        part: PartNo(part),
                        part_start: SampleOffset(start),
                        length: Samples(length as u64),
                        voiced: true,
                    };
                    wishes.extend(hear_wishes(&[dictation.step(TimeMs(now), &cut)]));
                }
            }
        }
        now += 10;
        dictation.step(
            TimeMs(now),
            &Command::Stop {
                next_part: PartNo(parts),
            },
        );
        for _ in 0..60 {
            if dictation.is_finished() {
                break;
            }
            for wish in std::mem::take(&mut wishes) {
                if rng.chance(700) {
                    now += 10;
                    wishes.extend(hear_wishes(&[heard(&mut dictation, now, wish.id, "fine")]));
                }
            }
            now += 2_000;
            let step = dictation.step(TimeMs(now), &Command::Tick);
            wishes.extend(hear_wishes(&[step]));
        }
        assert!(dictation.is_finished(), "{label}: never finished");
        assert_eq!(
            dictation.kept_sound(),
            Samples(0),
            "{label}: sound left behind"
        );
    }
}

// Deliberate break: in crates/shruti-core/src/base/spoken.rs, `impl fmt::Debug for Spoken`, print
// the text itself (`write!(formatter, "Spoken({} chars)", self.char_count())` →
// `write!(formatter, "Spoken({})", self.0)`). Heard words then reach every step's debug text.
// Caught by heard_words_never_appear_in_the_debug_of_any_step and
// debug_of_heard_text_clips_and_frames_shows_lengths_only.
