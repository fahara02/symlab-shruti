//! Guarantee 3, Action faults don't halt: a failing recogniser, placer or reader of live words
//! does not stop the rest; words still arrive when placing fails, and other dictations never
//! notice. This file makes every result fail in every way, checks that each fault is an entry in
//! the step's failures while the step does its other work, and that phrases are still written.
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

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;
const CLOUD: RecogniserNo = RecogniserNo(0);
const LOCAL: RecogniserNo = RecogniserNo(1);

/// A dictation whose every step is checked by the shared observer.
struct Run {
    dictation: Dictation,
    observer: Observer,
}

impl Run {
    fn new(label: &str, change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(change);
        let mut observer = Observer::new(label.to_owned());
        observer.see(&dictation, &step, true);
        Run {
            dictation,
            observer,
        }
    }

    fn plain(label: &str) -> Run {
        Run::new(label, |draft| draft.live_words = false)
    }

    fn send(&mut self, at: u64, command: &Command) -> Step {
        let step = self.dictation.step(TimeMs(at), command);
        self.observer.see(&self.dictation, &step, true);
        assert!(
            !matches!(step.answer, Answer::Refused(_)),
            "{}: the test's own command was refused: {:?}",
            self.observer.label,
            step.answer
        );
        step
    }

    fn tick(&mut self, at: u64) -> Step {
        self.send(at, &Command::Tick)
    }

    /// Sends a whole part of one second and its cut; returns the hearing wish it caused.
    fn say(&mut self, at: u64, part: u32) -> HearWish {
        let start = u64::from(part) * 100_000;
        let mut steps: Vec<Step> = frames(part, start, SECOND)
            .into_iter()
            .map(|frame| self.send(at, &Command::Sound(frame)))
            .collect();
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(SECOND as u64),
            voiced: true,
        };
        steps.push(self.send(at, &cut));
        let wishes = hear_wishes(&steps);
        assert_eq!(wishes.len(), 1, "{}: one hearing", self.observer.label);
        wishes[0].clone()
    }

    fn answer(&mut self, at: u64, wish: WishId, answer: WishAnswer) -> Step {
        self.send(at, &Command::Result { wish, answer })
    }

    fn hear(&mut self, at: u64, wish: WishId, text: &str) -> Step {
        self.answer(at, wish, heard_text(text))
    }

    /// Speaks a part, has it heard, and returns the step with its phrase.
    fn phrase(&mut self, at: u64, part: u32, text: &str) -> Step {
        let wish = self.say(at, part);
        let step = self.hear(at + 1, wish.id, text);
        assert_eq!(
            phrases_in(&step).len(),
            1,
            "{}: phrase",
            self.observer.label
        );
        step
    }
}

fn heard_text(text: &str) -> WishAnswer {
    WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        provisional: false,
    }
}

fn hears(step: &Step) -> Vec<HearWish> {
    hear_wishes(std::slice::from_ref(step))
}

fn places(step: &Step) -> Vec<PlaceWish> {
    place_wishes(std::slice::from_ref(step))
}

fn phrases_in(step: &Step) -> Vec<Phrase> {
    step.events
        .iter()
        .filter_map(|event| {
            if let EventKind::Phrase(phrase) = &event.kind {
                Some((**phrase).clone())
            } else {
                None
            }
        })
        .collect()
}

fn placed(step: &Step) -> bool {
    step.events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Placed(_)))
}

fn live_wishes(step: &Step) -> Vec<LiveWish> {
    step.wishes
        .iter()
        .filter_map(|wish| {
            if let Wish::ReadLive(live) = wish {
                Some(live.clone())
            } else {
                None
            }
        })
        .collect()
}

fn forgotten(step: &Step) -> Vec<WishId> {
    step.wishes
        .iter()
        .filter_map(|wish| {
            if let Wish::Forget(id) = wish {
                Some(*id)
            } else {
                None
            }
        })
        .collect()
}

const WHYS: [WishFailed; 3] = [
    WishFailed::Error,
    WishFailed::Refused,
    WishFailed::Unavailable,
];

// covers: REQ-HALT-001
#[test]
fn a_failing_recogniser_is_an_entry_in_the_failures_and_the_step_goes_on() {
    for why in WHYS {
        let mut run = Run::plain(&format!("recogniser fails {why:?}"));
        let cloud = run.say(1_000, 0);
        let step = run.answer(1_100, cloud.id, WishAnswer::Failed(why));
        assert_eq!(step.answer, Answer::Taken, "{why:?}: the answer was taken");
        assert_eq!(
            step.failures,
            vec![Failure::HearingFailed {
                part: PartNo(0),
                recogniser: CLOUD,
                why
            }]
        );
        let local = hears(&step);
        assert_eq!(local.len(), 1, "{why:?}: the same step asks the next one");
        assert_eq!(local[0].recogniser, LOCAL);
        let step = run.answer(1_200, local[0].id, WishAnswer::Failed(why));
        assert_eq!(step.answer, Answer::Taken);
        assert_eq!(
            step.failures,
            vec![Failure::HearingFailed {
                part: PartNo(0),
                recogniser: LOCAL,
                why
            }]
        );
        assert!(
            step.events
                .iter()
                .any(|event| matches!(&event.kind, EventKind::NotHeard(n) if n.part == PartNo(0))),
            "{why:?}: the same step ends the part"
        );
        run.phrase(2_000, 1, "the left side");
    }
}

// covers: REQ-HALT-001
#[test]
fn a_refused_answer_is_an_entry_in_the_failures_and_the_step_goes_on() {
    let cases: [(String, AnswerFault); 5] = [
        ("left ".repeat(401), AnswerFault::TooLong),
        ("the left\u{0}".to_owned(), AnswerFault::ControlCharacters),
        ("\u{7f}".to_owned(), AnswerFault::ControlCharacters),
        ("αριστερά πλευρά".to_owned(), AnswerFault::ForeignScript),
        ("no ".repeat(30), AnswerFault::TooManyWords),
    ];
    for (text, why) in cases {
        let mut run = Run::plain(&format!("refused {why:?}"));
        let cloud = run.say(1_000, 0);
        let step = run.hear(1_100, cloud.id, &text);
        assert_eq!(step.answer, Answer::Taken, "{why:?}");
        assert_eq!(
            step.failures,
            vec![Failure::AnswerRefused {
                part: PartNo(0),
                recogniser: CLOUD,
                why
            }]
        );
        let local = hears(&step);
        assert_eq!(local.len(), 1, "{why:?}: the same step asks the next one");
        let step = run.hear(1_200, local[0].id, "the left side");
        assert_eq!(phrases_in(&step).len(), 1, "{why:?}: the phrase is written");
    }
}

// covers: REQ-HALT-001
#[test]
fn a_recogniser_out_of_time_is_an_entry_in_the_failures_and_the_step_goes_on() {
    let mut run = Run::plain("recogniser out of time");
    let cloud = run.say(1_000, 0);
    let step = run.tick(cloud.until.0);
    assert_eq!(step.answer, Answer::Taken);
    assert_eq!(
        step.failures,
        vec![Failure::HearingTimedOut {
            part: PartNo(0),
            recogniser: CLOUD
        }]
    );
    assert_eq!(forgotten(&step), vec![cloud.id]);
    assert_eq!(hears(&step).len(), 1, "the same step asks the next one");
}

// covers: REQ-HALT-001, REQ-HALT-002
#[test]
fn a_failing_placer_is_an_entry_in_the_failures_and_the_phrase_stands() {
    for why in WHYS {
        let mut run = Run::plain(&format!("placer fails {why:?}"));
        let step = run.phrase(1_000, 0, "the left side");
        let place = places(&step);
        assert_eq!(place.len(), 1);
        let step = run.answer(1_100, place[0].id, WishAnswer::Failed(why));
        assert_eq!(step.answer, Answer::Taken);
        assert_eq!(
            step.failures,
            vec![Failure::PlacementFailed { wish: place[0].id }]
        );
        assert_eq!(phrases(&run.dictation).len(), 1, "the phrase stands");
        let tally = run.dictation.tally().unwrap();
        assert_eq!(tally.not_placed, 3, "its words are not placed, and counted");
        let step = run.phrase(2_000, 1, "no water");
        assert_eq!(places(&step).len(), 1, "a new placement is asked for");
    }
}

// covers: REQ-HALT-001
#[test]
fn a_placement_that_does_not_come_in_time_is_an_entry_in_the_failures() {
    let mut run = Run::plain("placer out of time");
    let place = places(&run.phrase(1_000, 0, "the left side"));
    assert!(run.tick(place[0].until.0 - 1).failures.is_empty());
    let step = run.tick(place[0].until.0);
    assert_eq!(step.answer, Answer::Taken);
    assert_eq!(
        step.failures,
        vec![Failure::PlacementFailed { wish: place[0].id }]
    );
    assert_eq!(forgotten(&step), vec![place[0].id]);
    assert_eq!(run.dictation.waiting(), 0);
}

fn item(field: &str, row: u32, spans: Vec<Span>) -> ProposedItem {
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId(field.to_owned()),
            row,
        },
        certainty: Certainty::Certain,
        spans,
    }
}

fn span(part: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(part)),
        words: WordRange { start, end },
    }
}

/// Proposals that are refused for the phrase "the left side" of part 0, with the reason.
fn refused_proposals() -> Vec<(Proposal, PlacementFault)> {
    let one = |item: ProposedItem| Proposal {
        forms: Vec::new(),
        items: vec![item],
    };
    let mut unknown_keep = item("notes", 0, vec![span(0, 0, 1)]);
    unknown_keep.keep = Some(ItemId(400));
    vec![
        (
            one(item("notes", 0, vec![span(0, 1, 2)])),
            PlacementFault::SplitsDecisive,
        ),
        (
            one(item("nowhere", 0, vec![span(0, 0, 3)])),
            PlacementFault::UnknownField,
        ),
        (
            one(item("rows", 1, vec![span(0, 0, 3)])),
            PlacementFault::UnknownField,
        ),
        (
            one(item("notes", 2, vec![span(0, 0, 3)])),
            PlacementFault::BadRow,
        ),
        (
            one(item("name", 0, vec![span(0, 0, 3)])),
            PlacementFault::BadRow,
        ),
        (one(item("notes", 0, vec![])), PlacementFault::EmptySpan),
        (
            one(item("notes", 0, vec![span(0, 2, 2)])),
            PlacementFault::EmptySpan,
        ),
        (
            one(item("notes", 0, vec![span(0, 2, 1)])),
            PlacementFault::EmptySpan,
        ),
        (
            one(item("notes", 0, vec![span(0, 0, 4)])),
            PlacementFault::SpanOutOfRange,
        ),
        (
            one(item("notes", 0, vec![span(0, u32::MAX - 1, u32::MAX)])),
            PlacementFault::SpanOutOfRange,
        ),
        (
            one(item("notes", 0, vec![span(7, 0, 1)])),
            PlacementFault::SourceGone,
        ),
        (
            one(item("notes", 0, vec![span(0, 0, 2), span(0, 1, 3)])),
            PlacementFault::WordTwice,
        ),
        (
            Proposal {
                forms: Vec::new(),
                items: vec![
                    item("notes", 0, vec![span(0, 0, 2)]),
                    item("summary", 0, vec![span(0, 1, 2)]),
                ],
            },
            PlacementFault::WordTwice,
        ),
        (one(unknown_keep), PlacementFault::UnknownItem),
        (
            one(ProposedItem {
                spans: vec![span(0, 0, 1); 65],
                ..item("notes", 0, vec![])
            }),
            PlacementFault::TooMany,
        ),
        (
            Proposal {
                forms: Vec::new(),
                items: vec![item("notes", 0, vec![span(0, 0, 1)]); 4_001],
            },
            PlacementFault::TooMany,
        ),
    ]
}

// covers: REQ-HALT-001, REQ-HALT-002
#[test]
fn every_refused_placement_is_an_entry_in_the_failures_and_the_dictation_goes_on() {
    for (index, (proposal, why)) in refused_proposals().into_iter().enumerate() {
        let mut run = Run::plain(&format!("refused placement {index} {why:?}"));
        let place = places(&run.phrase(1_000, 0, "the left side"));
        let step = run.answer(1_100, place[0].id, WishAnswer::Placed(proposal));
        assert_eq!(step.answer, Answer::Taken, "{index}");
        assert_eq!(
            step.failures,
            vec![Failure::PlacementRefused { why }],
            "{index}"
        );
        assert!(!placed(&step), "{index}: nothing of it is placed");
        assert_eq!(run.dictation.board().items.len(), 0, "{index}");
        let retry = places(&step);
        assert_eq!(retry.len(), 1, "{index}: the placer is asked once more");
        assert_eq!(retry[0].refused, Some(why), "{index}: and told why");
        let step = run.phrase(2_000, 1, "no water");
        assert!(places(&step).is_empty(), "{index}: one placement at a time");
        let proposal = place_everything(run.dictation.board());
        let step = run.answer(2_100, retry[0].id, WishAnswer::Placed(proposal));
        assert!(placed(&step), "{index}: the next placement is taken");
    }
}

// covers: REQ-HALT-001
#[test]
fn a_placement_against_the_persons_words_is_refused_as_an_entry_in_the_failures() {
    let mut run = Run::plain("persons words");
    let place = places(&run.phrase(1_000, 0, "the left side"));
    let proposal = place_everything(run.dictation.board());
    let step = run.answer(1_100, place[0].id, WishAnswer::Placed(proposal));
    assert!(placed(&step));
    let id = run.dictation.board().items.iter().next().unwrap().id;
    let step = run.send(1_200, &Command::Edited { items: vec![id] });
    let place = places(&step);
    assert_eq!(place.len(), 1, "an edit asks for a new placement");
    let words = Proposal {
        forms: Vec::new(),
        items: vec![item("summary", 0, vec![span(0, 0, 1)])],
    };
    let step = run.answer(1_300, place[0].id, WishAnswer::Placed(words));
    assert_eq!(step.answer, Answer::Taken);
    let why = PlacementFault::PersonsWords;
    assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
    let place = places(&step);
    assert_eq!(place[0].refused, Some(why), "asked once more, told why");
    run.phrase(2_000, 1, "no water");
    let mut keep = item("summary", 0, vec![span(1, 0, 2)]);
    keep.keep = Some(id);
    let step = run.answer(
        2_100,
        place[0].id,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items: vec![keep],
        }),
    );
    assert_eq!(step.answer, Answer::Taken);
    let why = PlacementFault::PersonsItem;
    assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
    let retry = places(&step);
    assert_eq!(
        run.dictation.board().items.len(),
        1,
        "only the person's item"
    );
    let place = retry;
    assert_eq!(
        place[0].refused,
        Some(why),
        "a new phrase allows one more retry"
    );
    run.phrase(3_000, 2, "no water");
    let mut twice = item("summary", 0, vec![span(1, 0, 1)]);
    twice.keep = Some(ItemId(id.0 + 1));
    let step = run.answer(
        3_100,
        place[0].id,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items: vec![twice],
        }),
    );
    let why = PlacementFault::UnknownItem;
    assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
}

// covers: REQ-HALT-001
#[test]
fn a_stale_placement_is_an_entry_in_the_failures_and_a_new_one_is_asked_for() {
    let mut run = Run::plain("stale");
    let place = places(&run.phrase(1_000, 0, "the left side"));
    let step = run.send(1_100, &Command::Undo { part: None });
    assert_eq!(step.answer, Answer::Taken);
    let proposal = place_everything(run.dictation.board());
    let step = run.answer(1_200, place[0].id, WishAnswer::Placed(proposal));
    assert_eq!(step.answer, Answer::Taken);
    assert_eq!(
        step.failures,
        vec![Failure::PlacementRefused {
            why: PlacementFault::Stale
        }]
    );
    assert_eq!(places(&step).len(), 1, "the same step asks for a new one");
}

// covers: REQ-HALT-001
#[test]
fn a_placement_that_leaves_words_out_is_taken_and_the_miss_is_an_entry_in_the_failures() {
    let mut run = Run::plain("uncovered");
    let place = places(&run.phrase(1_000, 0, "the left side"));
    let proposal = Proposal {
        forms: Vec::new(),
        items: vec![item("notes", 0, vec![span(0, 0, 1)])],
    };
    let step = run.answer(1_100, place[0].id, WishAnswer::Placed(proposal));
    assert!(placed(&step));
    assert_eq!(step.failures, vec![Failure::WordsNotCovered { count: 2 }]);
}

// covers: REQ-HALT-001
#[test]
fn a_failing_reader_of_live_words_is_an_entry_in_the_failures_and_sound_still_comes_in() {
    for fault in 0..5 {
        let mut run = Run::new(&format!("live fault {fault}"), |_| {});
        let all = frames(0, 0, 3 * SECOND);
        let mut sent = 0;
        let mut live = None;
        while live.is_none() {
            let step = run.send(1_000, &Command::Sound(all[sent].clone()));
            sent += 1;
            live = live_wishes(&step).into_iter().next();
        }
        let live = live.unwrap();
        let text = |text: &str| WishAnswer::Live {
            text: Spoken::new(text.to_owned()),
        };
        let step = match fault {
            0 => run.answer(1_100, live.id, WishAnswer::Failed(WishFailed::Error)),
            1 => run.answer(1_100, live.id, text("the\u{0}left")),
            2 => run.answer(1_100, live.id, text("ডান বাম")),
            3 => run.answer(1_100, live.id, text(&"x".repeat(5_000))),
            _ => run.tick(live.until.0),
        };
        assert_eq!(step.answer, Answer::Taken, "live fault {fault}");
        assert_eq!(
            step.failures,
            vec![Failure::LiveFailed { part: PartNo(0) }],
            "live fault {fault}"
        );
        assert!(
            step.live.is_empty(),
            "live fault {fault}: no live words from it"
        );
        let step = run.send(live.until.0 + 1, &Command::Sound(all[sent].clone()));
        assert_eq!(
            step.answer,
            Answer::Taken,
            "live fault {fault}: sound still comes in"
        );
    }
}

// covers: REQ-HALT-001
#[test]
fn a_live_answer_of_the_wrong_kind_is_ignored_and_the_reading_still_awaited() {
    let mut run = Run::new("live wrong kind", |_| {});
    let mut live = None;
    for frame in frames(0, 0, 2 * SECOND) {
        let step = run.send(1_000, &Command::Sound(frame));
        live = live.or_else(|| live_wishes(&step).into_iter().next());
    }
    let live = live.unwrap();
    let step = run.answer(1_100, live.id, heard_text("the left"));
    assert_eq!(step.answer, Answer::Ignored(Ignored::WrongKind));
    assert!(step.failures.is_empty());
    let step = run.answer(
        1_200,
        live.id,
        WishAnswer::Live {
            text: Spoken::new("the left".to_owned()),
        },
    );
    assert_eq!(step.live.len(), 1, "the right answer still counts");
}

// covers: REQ-HALT-001
#[test]
fn many_faults_in_one_step_are_all_listed_and_the_step_does_all_its_other_work() {
    let mut run = Run::new("many faults", |_| {});
    let place = places(&run.phrase(1_000, 0, "the left side"));
    let first = run.say(1_100, 1);
    let second = run.say(1_100, 2);
    let mut live = None;
    for frame in frames(3, 300_000, 2 * SECOND) {
        let step = run.send(1_200, &Command::Sound(frame));
        live = live.or_else(|| live_wishes(&step).into_iter().next());
    }
    let live = live.unwrap();
    let step = run.tick(30_000);
    assert_eq!(step.answer, Answer::Taken);
    let expected = [
        Failure::HearingTimedOut {
            part: PartNo(1),
            recogniser: CLOUD,
        },
        Failure::HearingTimedOut {
            part: PartNo(2),
            recogniser: CLOUD,
        },
        Failure::LiveFailed { part: PartNo(3) },
        Failure::PlacementFailed { wish: place[0].id },
    ];
    for failure in expected {
        assert!(step.failures.contains(&failure), "{failure:?} is listed");
    }
    let gone = forgotten(&step);
    for wish in [first.id, second.id, live.id, place[0].id] {
        assert!(gone.contains(&wish), "every given-up wish is forgotten");
    }
    let fallbacks = hears(&step);
    let asked: Vec<PartNo> = fallbacks.iter().map(|wish| wish.part).collect();
    assert_eq!(
        asked,
        vec![PartNo(1), PartNo(2)],
        "the same step asks the fallbacks"
    );
    assert!(
        step.events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Placed(_))),
        "nothing is placed by the faults"
    );
    let cut = Command::Cut {
        part: PartNo(3),
        part_start: SampleOffset(300_000),
        length: Samples(2 * SECOND as u64),
        voiced: true,
    };
    for wish in fallbacks {
        let step = run.answer(30_001, wish.id, WishAnswer::Failed(WishFailed::Unavailable));
        assert_eq!(step.failures.len(), 1, "each failure is listed in its step");
    }
    let wishes = hears(&run.send(30_001, &cut));
    assert_eq!(wishes.len(), 1);
    let step = run.hear(30_002, wishes[0].id, "no water");
    assert_eq!(phrases_in(&step).len(), 1, "the next part is still written");
}

/// What the placer does with one placement wish.
#[derive(Clone, Copy, Debug)]
enum PlacerFault {
    Failed,
    Refused,
    Late,
    WrongKind,
}

// covers: REQ-HALT-002
#[test]
fn phrases_are_written_when_every_placement_fails_or_is_refused() {
    let mut run = Run::plain("every placement fails");
    let faults = [
        PlacerFault::Failed,
        PlacerFault::Refused,
        PlacerFault::Late,
        PlacerFault::WrongKind,
    ];
    let mut pending: Vec<PlaceWish> = Vec::new();
    let mut at = 1_000;
    let mut words = 0;
    for part in 0..8_u32 {
        at += 20_000;
        let step = run.phrase(at, part, "the left side no");
        words += 4;
        pending.extend(places(&step));
        while let Some(place) = pending.pop() {
            let fault = faults[part as usize % faults.len()];
            let step = match fault {
                PlacerFault::Failed => {
                    run.answer(at + 2, place.id, WishAnswer::Failed(WishFailed::Error))
                }
                PlacerFault::Refused => {
                    let proposal = Proposal {
                        forms: Vec::new(),
                        items: vec![item("nowhere", 0, vec![span(part, 0, 4)])],
                    };
                    run.answer(at + 2, place.id, WishAnswer::Placed(proposal))
                }
                PlacerFault::Late => run.tick(place.until.0),
                PlacerFault::WrongKind => {
                    let step = run.answer(at + 2, place.id, heard_text("left"));
                    assert_eq!(step.answer, Answer::Ignored(Ignored::WrongKind));
                    run.tick(place.until.0)
                }
            };
            assert_eq!(step.failures.len(), 1, "part {part}: {fault:?} is listed");
            pending.extend(places(&step));
            at = at.max(place.until.0);
        }
        assert_eq!(phrases(&run.dictation).len(), part as usize + 1);
    }
    let step = run.send(
        at + 1,
        &Command::Stop {
            next_part: PartNo(8),
        },
    );
    let mut finished = finished_with(&step);
    let mut tick = at + 1;
    while finished.is_none() {
        tick += 1_000;
        assert!(tick < at + 100_000, "the dictation finishes");
        let step = run.tick(tick);
        finished = finished_with(&step);
    }
    assert_eq!(finished, Some(8), "every phrase was written");
    let tally = run.dictation.tally().unwrap();
    // Words of placements refused twice are shown by the core as "not placed" items.
    let not_placed = tally.not_placed + tally.shown_not_placed;
    assert_eq!(
        not_placed, words,
        "every word is there, not placed: {tally:?}"
    );
    assert_eq!(tally.in_fields, 0, "nothing is in a field: {tally:?}");
    run.observer.check_all_ended(8);
}

/// The phrases a step's `Finished` event counts, if it has one.
fn finished_with(step: &Step) -> Option<u32> {
    step.events.iter().find_map(|event| {
        if let EventKind::Finished { phrases, .. } = event.kind {
            Some(phrases)
        } else {
            None
        }
    })
}

/// The script of a dictation that behaves: three phrases, placed, then stopped.
fn calm_dictation(run: &mut Run, wild: &mut dyn FnMut(u64)) {
    for part in 0..3_u32 {
        let at = 1_000 + u64::from(part) * 1_000;
        wild(at);
        let wish = run.say(at, part);
        wild(at);
        let step = run.hear(at + 1, wish.id, "the left side");
        wild(at);
        let place = places(&step);
        let proposal = place_everything(run.dictation.board());
        run.answer(at + 2, place[0].id, WishAnswer::Placed(proposal));
    }
    wild(9_000);
    run.send(
        9_000,
        &Command::Stop {
            next_part: PartNo(3),
        },
    );
    assert!(run.dictation.is_finished());
}

// covers: REQ-HALT-001
#[test]
fn a_dictation_going_wild_is_not_noticed_by_another() {
    let mut alone = Run::plain("alone");
    calm_dictation(&mut alone, &mut |_| {});
    for seed in 0..20 {
        let mut rng = Rng::new(seed);
        let (mut wild, _) = start_with(|draft| draft.live_words = false);
        let mut wishes: Vec<WishId> = vec![WishId::default()];
        let mut beside = Run::plain(&format!("beside a wild one, seed {seed}"));
        calm_dictation(&mut beside, &mut |at| {
            for _ in 0..rng.between(0, 30) {
                let command = match rng.below(5) {
                    0 => Command::Sound(Frame {
                        part: PartNo(rng.below(4) as u32),
                        part_start: SampleOffset(rng.below(4) * 100_000),
                        offset: Samples(rng.below(20) * 800),
                        pcm: tone(rng.between(0, 3_000) as usize, 1),
                    }),
                    1 => Command::Cut {
                        part: PartNo(rng.below(4) as u32),
                        part_start: SampleOffset(rng.below(4) * 100_000),
                        length: Samples(rng.below(30_000)),
                        voiced: true,
                    },
                    2 => Command::Tick,
                    _ => Command::Result {
                        wish: *rng.pick(&wishes),
                        answer: WishAnswer::Failed(WishFailed::Error),
                    },
                };
                let when = at + rng.below(40_000);
                let step = wild.step(TimeMs(when), &command);
                assert!(!matches!(step.answer, Answer::Fault(_)));
                wishes.extend(step.wishes.iter().filter_map(|wish| match wish {
                    Wish::Hear(hear) => Some(hear.id),
                    Wish::ReadLive(_) | Wish::Place(_) | Wish::Forget(_) => None,
                }));
            }
        });
        assert_eq!(
            beside.dictation.encoded().bytes(),
            alone.dictation.encoded().bytes(),
            "seed {seed}: the calm dictation noticed the wild one"
        );
    }
}

fn seeds(default: u64) -> std::ops::Range<u64> {
    if let Some(seed) = std::env::var("SHRUTI_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        return seed..seed + 1;
    }
    0..default
}

/// Answers every wish of a step at once, mostly with a failure; returns the parts a recogniser
/// heard. Placements always fail or are refused.
fn fail_mostly((rng, run): (&mut Rng, &mut Run), step: &Step, at: u64, heard: &mut Vec<PartNo>) {
    let mut queue: Vec<Wish> = step.wishes.clone();
    let mut answered = 0;
    while let Some(wish) = queue.pop() {
        // Every answer here is given at once; a core that answered each with a new wish for
        // ever would hang this loop, so it fails instead, naming the wish.
        answered += 1;
        assert!(
            answered < 1_000,
            "{}: the core keeps making wishes: {wish:?}",
            run.observer.label
        );
        let next = match wish {
            Wish::Hear(hear) => {
                let good = rng.chance(250) && !heard.contains(&hear.part);
                let answer = if good {
                    heard.push(hear.part);
                    heard_text("the left side")
                } else {
                    match rng.below(3) {
                        0 => WishAnswer::Failed(*rng.pick(&WHYS)),
                        1 => heard_text("left\u{1}"),
                        _ => heard_text("правый"),
                    }
                };
                run.answer(at, hear.id, answer)
            }
            Wish::Place(place) => {
                let answer = if rng.chance(500) {
                    WishAnswer::Failed(*rng.pick(&WHYS))
                } else {
                    WishAnswer::Placed(Proposal {
                        forms: Vec::new(),
                        items: vec![item("notes", 0, vec![span(999, 0, 1)])],
                    })
                };
                run.answer(at, place.id, answer)
            }
            Wish::ReadLive(_) | Wish::Forget(_) => continue,
        };
        assert_eq!(next.answer, Answer::Taken, "{}", run.observer.label);
        queue.extend(next.wishes.clone());
    }
}

// covers: REQ-HALT-001, REQ-HALT-002
#[test]
fn when_every_result_fails_the_dictation_goes_on_and_writes_what_was_heard() {
    for seed in seeds(150) {
        let mut rng = Rng::new(seed);
        let mut run = Run::plain(&format!("every result fails, seed {seed}"));
        let count = rng.between(1, 10) as u32;
        let mut heard = Vec::new();
        for part in 0..count {
            let at = u64::from(part) * 100;
            let start = u64::from(part) * 100_000;
            let length = rng.between(1, 20) as usize * FRAME;
            let mut steps: Vec<Step> = frames(part, start, length)
                .into_iter()
                .map(|frame| run.send(at, &Command::Sound(frame)))
                .collect();
            let cut = Command::Cut {
                part: PartNo(part),
                part_start: SampleOffset(start),
                length: Samples(length as u64),
                voiced: true,
            };
            steps.push(run.send(at, &cut));
            for step in &steps {
                fail_mostly((&mut rng, &mut run), step, at, &mut heard);
            }
        }
        let step = run.send(
            10_000,
            &Command::Stop {
                next_part: PartNo(count),
            },
        );
        fail_mostly((&mut rng, &mut run), &step, 10_000, &mut heard);
        let mut at = 10_000;
        while !run.dictation.is_finished() {
            at += 500;
            assert!(at < 200_000, "seed {seed}: the dictation finishes");
            let step = run.tick(at);
            fail_mostly((&mut rng, &mut run), &step, at, &mut heard);
        }
        let written: Vec<PartNo> = phrases(&run.dictation).iter().map(|p| p.part).collect();
        heard.sort();
        assert_eq!(written, heard, "seed {seed}: every heard part is written");
        run.observer.check_all_ended(count);
    }
}

// Deliberate break: in crates/shruti-core/src/dictation/stepper.rs, make `failure` drop what it
// is given (`self.step.failures.push(failure);` becomes `let _ = failure;`). Faults then vanish
// instead of being listed: `a_failing_recogniser_is_an_entry_in_the_failures_and_the_step_goes_on`
// and every other test here that expects an entry in `step.failures` fail.
