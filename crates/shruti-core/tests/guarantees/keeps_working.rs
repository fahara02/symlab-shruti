//! Guarantee 2, Always keeps working: after any fault the next phrase is heard normally, and
//! nothing waits for ever. This file answers with silence, failures and hostile text, moves the
//! clock back and far forward, and checks each time that the next part is heard as if nothing
//! had happened and that a stopped dictation always finishes, also in a seeded random world.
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

use std::collections::BTreeMap;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;
/// The first recogniser of `draft()`, "cloud".
const CLOUD: RecogniserNo = RecogniserNo(0);
/// The second recogniser of `draft()`, "local", a fallback.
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
        step
    }

    fn tick(&mut self, at: u64) -> Step {
        self.send(at, &Command::Tick)
    }

    /// Sends a whole part of one second and its cut; returns every step.
    fn speak(&mut self, at: u64, part: u32) -> Vec<Step> {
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
        steps
    }

    /// Speaks a part and returns the one hearing wish it caused.
    fn say(&mut self, at: u64, part: u32) -> HearWish {
        let wishes = hear_wishes(&self.speak(at, part));
        assert_eq!(
            wishes.len(),
            1,
            "{}: one hearing per part",
            self.observer.label
        );
        wishes[0].clone()
    }

    fn answer(&mut self, at: u64, wish: WishId, answer: WishAnswer) -> Step {
        self.send(at, &Command::Result { wish, answer })
    }

    fn hear(&mut self, at: u64, wish: WishId, text: &str) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        self.answer(at, wish, answer)
    }

    /// Speaks `part` at `at` and checks it is heard normally: the first recogniser is asked
    /// with a full budget, and its answer becomes a settled phrase at once.
    fn heard_normally(&mut self, at: u64, part: u32) -> Step {
        let label = self.observer.label.clone();
        let wish = self.say(at, part);
        assert_eq!(
            wish.recogniser, CLOUD,
            "{label}: the first recogniser is asked first"
        );
        assert_eq!(wish.part, PartNo(part), "{label}: the wish is for the part");
        assert!(!wish.second, "{label}: a first hearing");
        let settings = self.dictation.settings();
        let budget = settings.recogniser(CLOUD).unwrap().answer_budget().0;
        assert!(wish.until >= TimeMs(at + budget), "{label}: a full budget");
        assert_eq!(wish.sound.len(), SECOND, "{label}: all its sound");
        let step = self.hear(at + 10, wish.id, "the left side");
        assert_eq!(step.answer, Answer::Taken, "{label}");
        let written = phrases_in(&step);
        assert_eq!(written.len(), 1, "{label}: the phrase is written at once");
        let phrase = &written[0];
        assert_eq!(phrase.part, PartNo(part), "{label}");
        assert_eq!(phrase.text.as_str(), "the left side", "{label}");
        assert_eq!(phrase.recogniser, CLOUD, "{label}");
        assert!(
            phrase.doubt.is_settled(),
            "{label}: heard normally is settled"
        );
        assert!(step.failures.is_empty(), "{label}: no failure");
        step
    }
}

fn hears(step: &Step) -> Vec<HearWish> {
    hear_wishes(std::slice::from_ref(step))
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

fn not_heard_in(step: &Step) -> Vec<NotHeard> {
    step.events
        .iter()
        .filter_map(|event| {
            if let EventKind::NotHeard(not_heard) = &event.kind {
                Some(not_heard.clone())
            } else {
                None
            }
        })
        .collect()
}

fn forgotten(step: &Step) -> Vec<WishId> {
    step.wishes
        .iter()
        .filter_map(|wish| match wish {
            Wish::Forget(id) => Some(*id),
            Wish::Hear(_) | Wish::ReadLive(_) | Wish::Place(_) => None,
        })
        .collect()
}

fn live_wishes(step: &Step) -> Vec<LiveWish> {
    step.wishes
        .iter()
        .filter_map(|wish| match wish {
            Wish::ReadLive(live) => Some(live.clone()),
            Wish::Hear(_) | Wish::Place(_) | Wish::Forget(_) => None,
        })
        .collect()
}

fn finished(step: &Step) -> bool {
    step.events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Finished { .. }))
}

/// A fault a recogniser can make.
#[derive(Clone, Copy, Debug)]
enum Fault {
    Failed(WishFailed),
    TooLong,
    Control,
    Foreign,
    TooManyWords,
    Silent,
}

const FAULTS: [Fault; 8] = [
    Fault::Failed(WishFailed::Error),
    Fault::Failed(WishFailed::Refused),
    Fault::Failed(WishFailed::Unavailable),
    Fault::TooLong,
    Fault::Control,
    Fault::Foreign,
    Fault::TooManyWords,
    Fault::Silent,
];

/// Makes the recogniser of `wish` commit `fault` at `at`; a silent one is waited out. Returns
/// the step in which the fault took effect.
fn commit_fault(run: &mut Run, wish: &HearWish, fault: Fault, at: u64) -> Step {
    let text = |text: String| WishAnswer::Heard {
        text: Spoken::new(text),
        confidence: None,
        provisional: false,
    };
    let answer = match fault {
        Fault::Failed(why) => WishAnswer::Failed(why),
        Fault::TooLong => text("left ".repeat(500)),
        Fault::Control => text("the left\u{0} side\u{1b}[2J".to_owned()),
        Fault::Foreign => text("αριστερά πλευρά".to_owned()),
        Fault::TooManyWords => text("no ".repeat(40)),
        Fault::Silent => return run.tick(wish.until.0),
    };
    run.answer(at, wish.id, answer)
}

// covers: REQ-WORK-001
#[test]
fn a_recogniser_that_never_answers_is_given_up_at_its_budget_and_the_next_is_asked() {
    let mut run = Run::plain("silent cloud");
    let cloud = run.say(1_000, 0);
    assert_eq!(cloud.until, TimeMs(7_000), "the default budget is 6 s");
    let before = run.tick(6_999);
    assert!(before.failures.is_empty(), "not given up before its budget");
    assert!(
        before.wishes.is_empty(),
        "nobody else asked before the budget"
    );
    assert_eq!(run.dictation.waiting(), 1);
    let at_budget = run.tick(7_000);
    assert_eq!(
        at_budget.failures,
        vec![Failure::HearingTimedOut {
            part: PartNo(0),
            recogniser: CLOUD
        }]
    );
    assert_eq!(
        forgotten(&at_budget),
        vec![cloud.id],
        "the host may stop the work"
    );
    let local = hears(&at_budget);
    assert_eq!(
        local.len(),
        1,
        "the next recogniser is asked in the same step"
    );
    assert_eq!(local[0].recogniser, LOCAL);
    assert_eq!(local[0].until, TimeMs(13_000), "its own budget from now");
    assert_eq!(local[0].sound, cloud.sound, "the same sound");
    let step = run.hear(7_100, local[0].id, "the left side");
    let written = phrases_in(&step);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].recogniser, LOCAL);
    assert!(written[0].doubt.provisional);
    let late = run.hear(7_200, cloud.id, "the right side");
    assert_eq!(late.answer, Answer::Ignored(Ignored::LateAnswer));
    assert!(late.events.is_empty());
    run.heard_normally(8_000, 1);
}

// covers: REQ-WORK-001
#[test]
fn a_recogniser_is_given_up_at_its_own_budget_when_the_settings_name_one() {
    let mut run = Run::new("own budget", |draft| {
        draft.live_words = false;
        draft.recognisers[0].answer_budget_ms = Some(250);
        draft.recognisers[1].answer_budget_ms = Some(100);
    });
    let cloud = run.say(1_000, 0);
    assert_eq!(cloud.until, TimeMs(1_250));
    assert!(run.tick(1_249).failures.is_empty());
    let step = run.tick(1_250);
    assert_eq!(step.failures.len(), 1);
    let local = hears(&step);
    assert_eq!(local[0].until, TimeMs(1_350));
    let step = run.tick(1_350);
    assert_eq!(
        step.failures,
        vec![Failure::HearingTimedOut {
            part: PartNo(0),
            recogniser: LOCAL
        }]
    );
    assert_eq!(not_heard_in(&step)[0].reason, NotHeardReason::AllFailed);
}

// covers: REQ-WORK-001, REQ-WORK-002
#[test]
fn when_no_recogniser_answers_the_part_ends_and_the_next_part_is_heard_normally() {
    let mut run = Run::plain("all silent");
    let cloud = run.say(1_000, 0);
    let local = hears(&run.tick(cloud.until.0));
    assert_eq!(local.len(), 1);
    let step = run.tick(local[0].until.0);
    let ended = not_heard_in(&step);
    assert_eq!(
        ended.len(),
        1,
        "the part ends when the last one is given up"
    );
    assert_eq!(ended[0].reason, NotHeardReason::AllFailed);
    assert_eq!(run.dictation.waiting(), 0, "nothing is awaited any more");
    run.heard_normally(14_000, 1);
}

// covers: REQ-WORK-001
#[test]
fn a_hanging_recogniser_cannot_use_up_the_part_budget_of_the_next_one() {
    let mut run = Run::new("own budgets", |draft| {
        draft.live_words = false;
        draft.limits.part_budget_ms = 500;
        draft.recognisers[0].answer_budget_ms = Some(6_000);
        draft.recognisers[1].answer_budget_ms = Some(6_000);
    });
    let cloud = run.say(1_000, 0);
    assert_eq!(
        cloud.until,
        TimeMs(7_000),
        "the first one has its own budget"
    );
    for at in [1_500, 1_501, 6_999] {
        let step = run.tick(at);
        assert!(step.events.is_empty(), "the part is not given up at {at}");
        assert!(step.failures.is_empty(), "nobody gave up at {at}");
    }
    let step = run.tick(7_000);
    let local = hears(&step);
    assert_eq!(
        local.len(),
        1,
        "the second one is still asked after the part budget"
    );
    assert_eq!(local[0].recogniser, LOCAL);
    assert_eq!(local[0].until, TimeMs(13_000), "with its own whole budget");
    let step = run.hear(12_999, local[0].id, "the left side");
    let written = phrases_in(&step);
    assert_eq!(written.len(), 1, "its answer becomes the phrase");
    assert_eq!(written[0].recogniser, LOCAL);
    assert_eq!(written[0].text.as_str(), "the left side");
    run.heard_normally(14_000, 1);
}

// covers: REQ-WORK-001
#[test]
fn a_part_is_given_up_only_when_every_recogniser_was_asked_and_failed() {
    let mut run = Run::new("every one asked", |draft| {
        draft.live_words = false;
        draft.limits.part_budget_ms = 500;
        draft.recognisers.push(RecogniserDraft::new("third"));
        for recogniser in &mut draft.recognisers {
            recogniser.answer_budget_ms = Some(1_000);
        }
    });
    let mut wish = run.say(1_000, 0);
    let mut asked = vec![wish.recogniser];
    loop {
        let step = run.tick(wish.until.0);
        let next = hears(&step);
        if next.is_empty() {
            let ended = not_heard_in(&step);
            assert_eq!(
                ended.len(),
                1,
                "the part ends when the last one is given up"
            );
            assert_eq!(ended[0].reason, NotHeardReason::AllFailed);
            break;
        }
        wish = next[0].clone();
        asked.push(wish.recogniser);
    }
    let all: Vec<RecogniserNo> = (0..3).map(RecogniserNo).collect();
    assert_eq!(asked, all, "every recogniser in the order was really asked");
    run.heard_normally(10_000, 1);
}

// covers: REQ-WORK-001, REQ-WORK-003
#[test]
fn with_one_answer_in_hand_a_slower_preferred_recogniser_is_waited_for_only_the_part_budget() {
    let mut run = Run::new("better answer", |draft| {
        draft.live_words = false;
        draft.second_hearing = true;
        draft.limits.part_budget_ms = 2_000;
        draft.recognisers[0].answer_budget_ms = Some(30_000);
        draft.recognisers[1].answer_budget_ms = Some(30_000);
    });
    let steps = run.speak(1_000, 0);
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 2, "both are asked at once");
    let cloud = wishes.iter().find(|wish| wish.recogniser == CLOUD).unwrap();
    let local = wishes.iter().find(|wish| wish.recogniser == LOCAL).unwrap();
    let step = run.hear(1_100, local.id, "the left side");
    assert!(step.events.is_empty(), "the preferred one is still awaited");
    assert!(
        run.tick(2_999).events.is_empty(),
        "waited for within the part budget"
    );
    let step = run.tick(3_000);
    let written = phrases_in(&step);
    assert_eq!(
        written.len(),
        1,
        "the part budget ends the wait for a better answer"
    );
    assert_eq!(written[0].recogniser, LOCAL);
    assert!(
        !written[0].doubt.is_settled(),
        "a fallback's text, not checked twice"
    );
    assert!(
        forgotten(&step).contains(&cloud.id),
        "the slow one is forgotten"
    );
    let placing = place_wishes(std::slice::from_ref(&step)).len();
    assert_eq!(placing, 1, "the phrase is to be placed");
    assert_eq!(
        run.dictation.waiting(),
        placing,
        "no hearing waits any more"
    );
}

// covers: REQ-WORK-002
#[test]
fn after_every_fault_of_the_first_recogniser_the_next_part_is_heard_normally() {
    for fault in FAULTS {
        let mut run = Run::plain(&format!("first fails {fault:?}"));
        let cloud = run.say(1_000, 0);
        let step = commit_fault(&mut run, &cloud, fault, 1_100);
        assert_eq!(step.failures.len(), 1, "{fault:?}: one failure");
        let local = hears(&step);
        assert_eq!(local.len(), 1, "{fault:?}: the fallback is asked");
        assert_eq!(local[0].recogniser, LOCAL);
        let step = run.hear(local[0].until.0 - 1, local[0].id, "the left side");
        assert_eq!(
            phrases_in(&step).len(),
            1,
            "{fault:?}: the fallback is heard"
        );
        run.heard_normally(20_000, 1);
        run.heard_normally(21_000, 2);
    }
}

// covers: REQ-WORK-002
#[test]
fn after_every_hearing_of_a_part_fails_the_next_part_is_heard_normally() {
    for first in FAULTS {
        for second in FAULTS {
            let mut run = Run::plain(&format!("both fail {first:?} {second:?}"));
            let cloud = run.say(1_000, 0);
            let step = commit_fault(&mut run, &cloud, first, 1_100);
            let local = hears(&step);
            assert_eq!(local.len(), 1);
            let at = step_moment(&step).max(1_200);
            let step = commit_fault(&mut run, &local[0], second, at);
            let ended = not_heard_in(&step);
            assert_eq!(ended.len(), 1, "{first:?} {second:?}: the part ends");
            assert_eq!(ended[0].reason, NotHeardReason::AllFailed);
            run.heard_normally(30_000, 1);
        }
    }
}

/// The moment of a step's last event, or 0.
fn step_moment(step: &Step) -> u64 {
    step.events.last().map_or(0, |event| event.at.0)
}

// covers: REQ-WORK-002
#[test]
fn after_every_fault_of_the_placer_the_next_part_is_heard_and_placed_normally() {
    let bad_proposal = Proposal {
        forms: Vec::new(),
        items: vec![ProposedItem {
            keep: None,
            place: Place::Field {
                field: FieldId("nowhere".to_owned()),
                row: 0,
            },
            certainty: Certainty::Certain,
            spans: vec![Span {
                source: Source::Part(PartNo(0)),
                words: WordRange { start: 0, end: 3 },
            }],
        }],
    };
    let wrong_kind = WishAnswer::Heard {
        text: Spoken::new("the left side".to_owned()),
        confidence: None,
        provisional: false,
    };
    let faults: [Option<WishAnswer>; 5] = [
        Some(WishAnswer::Failed(WishFailed::Error)),
        Some(WishAnswer::Failed(WishFailed::Unavailable)),
        Some(WishAnswer::Placed(bad_proposal)),
        Some(wrong_kind),
        None,
    ];
    for (index, fault) in faults.into_iter().enumerate() {
        let mut run = Run::plain(&format!("placer fault {index}"));
        let cloud = run.say(1_000, 0);
        let place = place_wishes(&[run.hear(1_100, cloud.id, "the left side")]);
        assert_eq!(place.len(), 1, "a placement is asked for the phrase");
        let step = match fault {
            Some(answer) => run.answer(1_200, place[0].id, answer),
            None => {
                let step = run.tick(place[0].until.0);
                assert_eq!(forgotten(&step), vec![place[0].id]);
                step
            }
        };
        // A refused placement is asked for once more; that one is left to run out too.
        let retry = place_wishes(std::slice::from_ref(&step));
        let last = retry.iter().map(|wish| wish.until).max();
        run.tick(last.unwrap_or(place[0].until).0 + 1);
        assert_eq!(run.dictation.waiting(), 0, "fault {index}: nothing awaited");
        let step = run.heard_normally(20_000, 1);
        let place = place_wishes(&[step]);
        assert_eq!(place.len(), 1, "fault {index}: the next placement is asked");
        let place = place[0].clone();
        let proposal = place_everything(run.dictation.board());
        let step = run.answer(20_200, place.id, WishAnswer::Placed(proposal));
        assert!(
            step.events
                .iter()
                .any(|event| matches!(event.kind, EventKind::Placed(_))),
            "fault {index}: the next placement is taken"
        );
    }
}

// covers: REQ-WORK-002
#[test]
fn after_every_fault_of_the_live_word_reader_live_words_and_the_part_go_on() {
    for fault in 0..4 {
        let mut run = Run::new(&format!("live fault {fault}"), |_| {});
        let all = frames(0, 0, 4 * SECOND);
        let mut sent = 0;
        let mut first = None;
        while first.is_none() {
            let step = run.send(
                1_000 + sent as u64 * 100,
                &Command::Sound(all[sent].clone()),
            );
            sent += 1;
            first = live_wishes(&step).into_iter().next();
        }
        let live = first.unwrap();
        let at = 1_000 + sent as u64 * 100;
        let step = match fault {
            0 => run.answer(at, live.id, WishAnswer::Failed(WishFailed::Error)),
            1 => run.answer(
                at,
                live.id,
                WishAnswer::Live {
                    text: Spoken::new("left\u{7}".to_owned()),
                },
            ),
            2 => run.answer(
                at,
                live.id,
                WishAnswer::Live {
                    text: Spoken::new("no ".repeat(300)),
                },
            ),
            _ => run.tick(live.until.0),
        };
        assert_eq!(
            step.failures,
            vec![Failure::LiveFailed { part: PartNo(0) }],
            "live fault {fault}"
        );
        assert_eq!(
            run.dictation.waiting(),
            0,
            "live fault {fault}: not awaited"
        );
        let mut again = None;
        while again.is_none() && sent < all.len() {
            let moment = live.until.0 + sent as u64 * 100;
            let step = run.send(moment, &Command::Sound(all[sent].clone()));
            sent += 1;
            again = live_wishes(&step).into_iter().next();
        }
        let again = again.expect("live words are read again after a fault");
        let step = run.answer(
            again.until.0 - 1,
            again.id,
            WishAnswer::Live {
                text: Spoken::new("the left".to_owned()),
            },
        );
        assert_eq!(
            step.live.len(),
            1,
            "live fault {fault}: live words come again"
        );
        let cut = Command::Cut {
            part: PartNo(0),
            part_start: SampleOffset(0),
            length: Samples(sent as u64 * FRAME as u64),
            voiced: true,
        };
        let wishes = hears(&run.send(again.until.0, &cut));
        assert_eq!(wishes.len(), 1);
        assert_eq!(wishes[0].recogniser, CLOUD);
        let step = run.hear(again.until.0 + 1, wishes[0].id, "the left side");
        assert!(phrases_in(&step)[0].doubt.is_settled());
    }
}

// covers: REQ-WORK-003
#[test]
fn a_moment_earlier_than_the_last_counts_as_the_last() {
    let mut run = Run::plain("clock back");
    let cloud = run.say(5_000, 0);
    assert_eq!(cloud.until, TimeMs(11_000));
    let step = run.tick(0);
    assert!(step.failures.is_empty() && step.events.is_empty());
    let step = run.hear(100, cloud.id, "the left side");
    let phrase_event = step
        .events
        .iter()
        .find(|e| matches!(e.kind, EventKind::Phrase(_)));
    assert_eq!(
        phrase_event.unwrap().at,
        TimeMs(5_000),
        "the moment is the last one"
    );
    let place = place_wishes(&[step]);
    assert_eq!(
        place[0].until,
        TimeMs(17_000),
        "budgets count from the last moment"
    );
    let later = run.say(30_000, 1);
    assert_eq!(later.until, TimeMs(36_000));
    for back in [0, 1_000, 29_999] {
        let step = run.tick(back);
        assert!(
            step.failures.is_empty(),
            "a moment back at {back} ends no wait"
        );
    }
    assert_eq!(run.dictation.waiting(), 1);
    let back = run.say(100, 2);
    assert_eq!(
        back.until,
        TimeMs(36_000),
        "a part spoken back in time counts from the last"
    );
    assert!(
        run.tick(35_999).failures.is_empty(),
        "not before its moment"
    );
    for event in run.dictation.events().windows(2) {
        assert!(event[0].at <= event[1].at, "events never go back in time");
    }
    let step = run.tick(36_000);
    assert_eq!(step.failures.len(), 2, "both waits end at their moment");
}

// covers: REQ-WORK-003
#[test]
fn a_jump_forward_ends_every_wait_that_is_due_in_one_step() {
    let mut run = Run::new("jump forward", |_| {});
    let cloud = run.say(1_000, 0);
    let step = run.hear(1_100, cloud.id, "the left side");
    let place = place_wishes(&[step]);
    assert_eq!(place.len(), 1, "a placement is awaited");
    // Part 1 never arrives. Part 2 is spoken and not cut; part 3 is complete.
    let open = frames(2, 200_000, 2 * SECOND);
    let mut live = None;
    for frame in open {
        let step = run.send(1_200, &Command::Sound(frame));
        live = live.or_else(|| live_wishes(&step).into_iter().next());
    }
    let live = live.expect("live words of part 2 are awaited");
    let hearing = hears(run.speak(1_300, 3).last().unwrap());
    assert_eq!(hearing.len(), 1, "part 3 is being heard");
    assert_eq!(
        run.dictation.waiting(),
        3,
        "a hearing, live words and a placement"
    );
    let step = run.tick(1_300 + 3_600_000);
    let failures = &step.failures;
    assert!(failures.contains(&Failure::HearingTimedOut {
        part: PartNo(3),
        recogniser: CLOUD
    }));
    assert!(failures.contains(&Failure::LiveFailed { part: PartNo(2) }));
    assert!(failures.contains(&Failure::PlacementFailed { wish: place[0].id }));
    let gone = forgotten(&step);
    for wish in [hearing[0].id, live.id, place[0].id] {
        assert!(gone.contains(&wish), "every due wish is forgotten");
    }
    assert!(
        step.events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Missing(missing) if missing.part == PartNo(1)
        )),
        "the missing part is reported"
    );
    let jump = 1_300 + 3_600_000;
    let fresh = live_wishes(&step);
    assert!(
        fresh.len() <= 1,
        "at most a new reading of the sound that came meanwhile"
    );
    for live in &fresh {
        assert_eq!(
            live.until,
            TimeMs(jump + 3_000),
            "a new wish counts from the jump"
        );
    }
    let next = hears(&step);
    assert_eq!(next.len(), 2, "two hearings start: {next:?}");
    let part3 = next.iter().find(|wish| wish.part == PartNo(3)).unwrap();
    assert_eq!(
        part3.recogniser, LOCAL,
        "the next recogniser of part 3 is asked"
    );
    assert_eq!(
        part3.until,
        TimeMs(jump + 6_000),
        "its whole budget from the jump"
    );
    let part2 = next.iter().find(|wish| wish.part == PartNo(2)).unwrap();
    assert_eq!(part2.recogniser, CLOUD, "the quiet part 2 is cut and heard");
    assert!(
        step.notes.contains(&Note::CutByEngine {
            part: PartNo(2),
            length: Samples(2 * SECOND as u64)
        }),
        "the client is told where part 2 was cut"
    );
    assert_eq!(
        run.dictation.waiting(),
        fresh.len() + 2,
        "nothing old is awaited after the jump"
    );
    let at = jump + 100;
    let step = run.hear(at + 1, part2.id, "the right side");
    assert_eq!(phrases_in(&step)[0].part, PartNo(2));
    let step = run.answer(at + 2, part3.id, WishAnswer::Failed(WishFailed::Error));
    assert_eq!(
        not_heard_in(&step).len(),
        1,
        "part 3 ends once its fallback failed"
    );
    run.heard_normally(at + 100, 4);
}

// covers: REQ-WORK-004
#[test]
fn a_stopped_dictation_finishes_when_the_world_never_answers() {
    let mut run = Run::new("world silent", |_| {});
    let _ = run.say(1_000, 0);
    let _ = run.say(1_000, 1);
    // Part 2 never arrives, part 3 is not cut, part 4 lost frames.
    for frame in frames(3, 300_000, SECOND) {
        run.send(1_100, &Command::Sound(frame));
    }
    for frame in frames(4, 400_000, SECOND).into_iter().step_by(2) {
        run.send(1_200, &Command::Sound(frame));
    }
    run.send(
        1_200,
        &Command::Cut {
            part: PartNo(4),
            part_start: SampleOffset(400_000),
            length: Samples(SECOND as u64),
            voiced: true,
        },
    );
    let step = run.send(
        1_300,
        &Command::Stop {
            next_part: PartNo(6),
        },
    );
    assert_eq!(step.answer, Answer::Taken);
    let limits = run.dictation.settings().limits().clone();
    let bound = 1_300
        + 8 * (limits.part_wait_ms + 100)
        + hearing_bound(run.dictation.settings())
        + 2 * (limits.place_budget_ms + 100);
    let mut at = 1_300;
    while !run.dictation.is_finished() {
        at += 100;
        assert!(at <= bound, "the dictation did not finish by {bound}");
        run.tick(at);
    }
    run.observer.check_all_ended(6);
    assert_eq!(run.dictation.waiting(), 0);
}

// covers: REQ-WORK-004
#[test]
fn a_stopped_dictation_finishes_also_at_the_end_of_time() {
    let mut run = Run::new("end of time", |_| {});
    let _ = run.say(1_000, 0);
    run.send(
        u64::MAX,
        &Command::Stop {
            next_part: PartNo(3),
        },
    );
    let mut ticks = 0;
    while !run.dictation.is_finished() {
        ticks += 1;
        assert!(
            ticks <= 10,
            "a few ticks at the end of time end the dictation"
        );
        let step = run.tick(u64::MAX);
        assert_eq!(finished(&step), run.dictation.is_finished());
    }
    run.observer.check_all_ended(3);
}

/// What the simulated world does with one wish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behaviour {
    Good,
    Fail,
    Hostile,
    Never,
    Late,
    WrongKind,
}

const BEHAVIOURS: [Behaviour; 6] = [
    Behaviour::Good,
    Behaviour::Fail,
    Behaviour::Hostile,
    Behaviour::Never,
    Behaviour::Late,
    Behaviour::WrongKind,
];

/// A random world around one dictation that is stopped; returns when it finished.
struct StopWorld {
    rng: Rng,
    run: Run,
    queue: BTreeMap<(u64, u64), Command>,
    order: u64,
    latest: u64,
}

impl StopWorld {
    fn new(seed: u64) -> StopWorld {
        let rng = Rng::new(seed);
        let mut choices = Rng::new(seed ^ 0x5EED);
        let run = Run::new(&format!("stop world seed {seed}"), |draft| {
            draft.second_hearing = choices.chance(300);
            draft.live_words = choices.chance(500);
            draft.placement = choices.chance(800);
            draft.limits.part_wait_ms = choices.between(0, 2_000);
            draft.limits.part_budget_ms = choices.between(500, 25_000);
            draft.limits.place_budget_ms = choices.between(100, 15_000);
            draft.limits.live_budget_ms = choices.between(100, 4_000);
            draft.limits.parallel_hearings_max = choices.between(1, 6);
            for recogniser in &mut draft.recognisers {
                recogniser.answer_budget_ms = Some(choices.between(100, 9_000));
            }
        });
        StopWorld {
            rng,
            run,
            queue: BTreeMap::new(),
            order: 0,
            latest: 0,
        }
    }

    fn at(&mut self, when: u64, command: Command) {
        self.order += 1;
        self.queue.insert((when, self.order), command);
    }

    /// Plans parts with lost, late and doubled frames, missing parts and missing cuts.
    fn plan(&mut self) -> (u32, u64) {
        let count = self.rng.between(1, 7) as u32;
        let mut at = 0;
        for part in 0..count {
            at += self.rng.between(0, 1_500);
            if self.rng.chance(100) {
                continue;
            }
            let start = u64::from(part) * 200_000;
            let length = self.rng.between(1, 30) as usize * FRAME / 2;
            for frame in frames(part, start, length) {
                at += 100;
                if self.rng.chance(150) {
                    continue;
                }
                let delay = if self.rng.chance(100) {
                    self.rng.between(0, 2_000)
                } else {
                    0
                };
                self.at(at + delay, Command::Sound(frame.clone()));
                if self.rng.chance(50) {
                    let again = at + self.rng.between(0, 900);
                    self.at(again, Command::Sound(frame));
                }
            }
            if !self.rng.chance(150) {
                let cut = Command::Cut {
                    part: PartNo(part),
                    part_start: SampleOffset(start),
                    length: Samples(length as u64),
                    voiced: true,
                };
                self.at(at + 10, cut);
            }
        }
        let stop_at = at + self.rng.between(0, 3_000);
        (count, stop_at)
    }

    /// The world's reply to the wishes of a step.
    fn react(&mut self, step: &Step, now: u64) {
        for wish in &step.wishes {
            let (id, until) = match wish {
                Wish::Hear(hear) => (hear.id, hear.until.0),
                Wish::ReadLive(live) => (live.id, live.until.0),
                Wish::Place(place) => (place.id, place.until.0),
                Wish::Forget(_) => continue,
            };
            let behaviour = *self.rng.pick(&BEHAVIOURS);
            let answer = self.answer_for(wish, behaviour);
            let when = match behaviour {
                Behaviour::Never => continue,
                Behaviour::Late => until + self.rng.between(0, 3_000),
                Behaviour::Good | Behaviour::Fail | Behaviour::Hostile | Behaviour::WrongKind => {
                    now + self.rng.below(until.saturating_sub(now).max(1))
                }
            };
            self.at(when, Command::Result { wish: id, answer });
        }
    }

    fn answer_for(&mut self, wish: &Wish, behaviour: Behaviour) -> WishAnswer {
        let text = |text: &str| Spoken::new(text.to_owned());
        match (wish, behaviour) {
            (_, Behaviour::Fail) => WishAnswer::Failed(*self.rng.pick(&[
                WishFailed::Error,
                WishFailed::Refused,
                WishFailed::Unavailable,
            ])),
            (_, Behaviour::Hostile) => WishAnswer::Heard {
                text: text("left\u{0}right"),
                confidence: None,
                provisional: false,
            },
            (Wish::Place(_), Behaviour::WrongKind) | (Wish::ReadLive(_), Behaviour::WrongKind) => {
                WishAnswer::Heard {
                    text: text("the left"),
                    confidence: None,
                    provisional: false,
                }
            }
            (_, Behaviour::WrongKind) => WishAnswer::Live {
                text: text("the left"),
            },
            (Wish::Place(_), _) => WishAnswer::Placed(place_everything(self.run.dictation.board())),
            (Wish::ReadLive(_), _) => WishAnswer::Live {
                text: text("the left"),
            },
            (_, _) => WishAnswer::Heard {
                text: text(
                    self.rng
                        .pick(&["the left side", "no water", "", "right 12"]),
                ),
                confidence: None,
                provisional: false,
            },
        }
    }

    /// Runs the world, stops, ticks until finished; checks the moment it finished.
    fn run(mut self) -> Vec<(PartNo, &'static str)> {
        let (count, stop_at) = self.plan();
        self.at(
            stop_at,
            Command::Stop {
                next_part: PartNo(count),
            },
        );
        let label = self.run.observer.label.clone();
        let limits = self.run.dictation.settings().limits().clone();
        let mut stop_moment = None;
        let mut tick_at = 0;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 100_000, "{label}: the run does not end");
            if self.run.dictation.is_finished() {
                break;
            }
            if self.queue.is_empty() || self.queue.first_key_value().unwrap().0.0 > tick_at {
                tick_at += self.rng.between(50, 500);
                if self.queue.is_empty() || self.queue.first_key_value().unwrap().0.0 > tick_at {
                    self.at(tick_at, Command::Tick);
                }
            }
            let ((when, _), command) = self.queue.pop_first().unwrap();
            let sent_at = if self.rng.chance(100) {
                when.saturating_sub(self.rng.between(0, 2_000))
            } else {
                when
            };
            self.latest = self.latest.max(sent_at);
            let step = self.run.send(sent_at, &command);
            if matches!(command, Command::Stop { .. }) {
                assert_eq!(step.answer, Answer::Taken, "{label}: stop is taken");
                stop_moment = Some(self.latest);
            }
            self.react(&step, self.latest);
            if let Some(stopped) = stop_moment {
                let bound = stopped
                    + 2_000
                    + (u64::from(count) + 2) * (limits.part_wait_ms + 500)
                    + u64::from(count) * hearing_bound(self.run.dictation.settings())
                    + 2 * (limits.place_budget_ms + 500)
                    + 500;
                assert!(
                    self.latest <= bound || self.run.dictation.is_finished(),
                    "{label}: not finished by {bound} after the stop at {stopped}"
                );
            }
        }
        self.run.observer.check_all_ended(count);
        assert_eq!(
            self.run.dictation.waiting(),
            0,
            "{label}: a wish outlived the end"
        );
        self.run.observer.endings.clone()
    }
}

/// The longest a part can be heard: each recogniser in turn with its own budget, then the part
/// budget for a better or second answer.
fn hearing_bound(settings: &Settings) -> u64 {
    let each: u64 = (0..16)
        .filter_map(|number| settings.recogniser(RecogniserNo(number)))
        .map(|recogniser| recogniser.answer_budget().0)
        .sum();
    each + settings.limits().part_budget_ms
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

// covers: REQ-WORK-004, REQ-WORK-002, REQ-WORK-003
#[test]
fn a_stopped_dictation_finishes_within_its_budgets_whatever_the_world_does() {
    let mut kinds = BTreeMap::new();
    for seed in seeds(400) {
        for (_, kind) in StopWorld::new(seed).run() {
            *kinds.entry(kind).or_insert(0) += 1;
        }
    }
    if seeds(400).count() > 1 {
        for kind in ["phrase", "not heard", "missing"] {
            assert!(
                kinds.get(kind).copied().unwrap_or(0) > 0,
                "no part ended as {kind}"
            );
        }
    }
}

// Deliberate break: in crates/shruti-core/src/recognition/hearing.rs, make `expire` never give
// up a waiting ask (`if ask.until.has_come(now) {` becomes `if false && ...`). A recogniser that
// never answers then holds its part for ever:
// `a_recogniser_that_never_answers_is_given_up_at_its_budget_and_the_next_is_asked` fails, and
// the seeded stop world reports a dictation that does not finish.
