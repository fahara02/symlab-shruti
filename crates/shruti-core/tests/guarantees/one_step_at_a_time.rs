//! Guarantee 6, One step at a time: phrases come out in the order spoken, even when a later one
//! is recognised first, and a gap in the sound is reported at its exact sample, never papered
//! over. This file answers the hearings of five parts in all 120 orders, ends parts in every way
//! in random orders, swaps, drops and repeats frames, leaves out whole parts, and checks the
//! samples of every gap and missing part against what was really sent.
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

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;

const WORDS: [&str; 7] = ["the", "water", "small", "dust", "seen", "normal", "listed"];

/// Every order of `0..count`.
fn permutations(count: usize) -> Vec<Vec<usize>> {
    if count == 0 {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for shorter in permutations(count - 1) {
        for at in 0..=shorter.len() {
            let mut order = shorter.clone();
            order.insert(at, count - 1);
            all.push(order);
        }
    }
    all
}

/// A random order of `0..count`.
fn shuffled(rng: &mut Rng, count: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    for index in (1..count).rev() {
        let other = rng.below(index as u64 + 1) as usize;
        order.swap(index, other);
    }
    order
}

/// A dictation without live words or placement, so that only parts end.
fn plain() -> (Dictation, Step) {
    start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
    })
}

/// A plain dictation whose client keeps its sound.
fn keeping() -> (Dictation, Step) {
    start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
        draft.keeps_sound = true;
    })
}

/// Watches a dictation's steps with the shared checks.
struct Watched {
    dictation: Dictation,
    observer: Observer,
}

impl Watched {
    fn new((dictation, start): (Dictation, Step), label: String) -> Watched {
        let mut observer = Observer::new(label);
        observer.see(&dictation, &start, true);
        Watched {
            dictation,
            observer,
        }
    }

    fn step(&mut self, at: u64, command: &Command) -> Step {
        let step = self.dictation.step(TimeMs(at), command);
        self.observer.see(&self.dictation, &step, true);
        step
    }

    fn speak(&mut self, at: u64, part: u32, start: u64, length: usize) -> Vec<Step> {
        let mut steps: Vec<Step> = frames(part, start, length)
            .into_iter()
            .map(|frame| self.step(at, &Command::Sound(frame)))
            .collect();
        steps.push(self.step(at, &cut(part, start, length)));
        steps
    }

    fn heard(&mut self, at: u64, wish: WishId, text: &str) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        self.step(at, &Command::Result { wish, answer })
    }
}

fn cut(part: u32, start: u64, length: usize) -> Command {
    Command::Cut {
        part: PartNo(part),
        part_start: SampleOffset(start),
        length: Samples(length as u64),
        voiced: true,
    }
}

fn texts(dictation: &Dictation) -> Vec<String> {
    phrases(dictation)
        .iter()
        .map(|phrase| phrase.text.as_str().to_owned())
        .collect()
}

// covers: REQ-ORDER-001
#[test]
fn phrases_come_out_in_spoken_order_whatever_order_the_hearings_answer_in() {
    let orders = permutations(5);
    assert_eq!(orders.len(), 120);
    for order in orders {
        let label = format!("order {order:?}");
        let mut watched = Watched::new(plain(), label.clone());
        let mut wishes = Vec::new();
        for part in 0..5_u32 {
            let steps = watched.speak(0, part, u64::from(part) * 20_000, SECOND);
            let heard = hear_wishes(&steps);
            assert_eq!(heard.len(), 1, "{label}: part {part} asked at once");
            wishes.push(heard[0].id);
        }
        let mut answered = [false; 5];
        for (index, part) in order.iter().enumerate() {
            let step = watched.heard(100 + index as u64, wishes[*part], WORDS[*part]);
            answered[*part] = true;
            let ready = answered.iter().take_while(|done| **done).count();
            let written = texts(&watched.dictation);
            assert_eq!(written.len(), ready, "{label}: phrases after part {part}");
            let expected: Vec<String> = WORDS[..ready].iter().map(|w| (*w).to_owned()).collect();
            assert_eq!(written, expected, "{label}: in the order spoken");
            let parts: Vec<u32> = step
                .events
                .iter()
                .filter_map(|event| match &event.kind {
                    EventKind::Phrase(phrase) => Some(phrase.part.0),
                    _ => None,
                })
                .collect();
            let previous = written.len() - parts.len();
            let in_step: Vec<u32> = (previous as u32..ready as u32).collect();
            assert_eq!(parts, in_step, "{label}: the step's phrases follow on");
        }
        assert_eq!(watched.observer.endings.len(), 5, "{label}");
    }
}

/// How a part of the random attack ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Phrase,
    NotHeard,
    Discarded,
    Empty,
    Missing,
}

impl Fate {
    fn ending(self) -> &'static str {
        match self {
            Fate::Phrase => "phrase",
            Fate::NotHeard => "not heard",
            Fate::Discarded | Fate::Empty => "discarded",
            Fate::Missing => "missing",
        }
    }
}

// covers: REQ-ORDER-001, REQ-ORDER-004
#[test]
fn seeded_parts_end_once_each_in_spoken_order_whatever_the_order_of_results() {
    let fates = [
        Fate::Phrase,
        Fate::Phrase,
        Fate::Phrase,
        Fate::NotHeard,
        Fate::Discarded,
        Fate::Empty,
        Fate::Missing,
    ];
    for seed in 0..400_u64 {
        let mut rng = Rng::new(seed);
        let count = rng.between(1, 8) as u32;
        let plan: Vec<Fate> = (0..count).map(|_| *rng.pick(&fates)).collect();
        let label = format!("seed {seed}: {plan:?}");
        let started = start_with(|draft| {
            draft.live_words = false;
            draft.placement = false;
            draft.limits.parallel_hearings_max = rng.between(1, 4);
            draft.limits.part_wait_ms = *rng.pick(&[0, 500, 1500]);
        });
        let mut watched = Watched::new(started, label.clone());
        let mut pool: Vec<HearWish> = Vec::new();
        for (part, fate) in plan.iter().enumerate() {
            let part = part as u32;
            let start = u64::from(part) * 20_000;
            match fate {
                Fate::Phrase | Fate::NotHeard => {
                    pool.extend(hear_wishes(&watched.speak(0, part, start, SECOND)));
                }
                Fate::Discarded => {
                    for frame in frames(part, start, SECOND).into_iter().take(3) {
                        watched.step(0, &Command::Sound(frame));
                    }
                    let step = watched.step(0, &Command::Discard { part: PartNo(part) });
                    assert_eq!(step.answer, Answer::Taken, "{label}");
                }
                Fate::Empty => {
                    let step = watched.step(0, &cut(part, start, 0));
                    pool.extend(hear_wishes(std::slice::from_ref(&step)));
                }
                Fate::Missing => {}
            }
        }
        let step = watched.step(
            0,
            &Command::Stop {
                next_part: PartNo(count),
            },
        );
        assert_eq!(step.answer, Answer::Taken, "{label}");
        let mut now = 0;
        let mut guard = 0;
        while !watched.dictation.is_finished() {
            guard += 1;
            assert!(guard < 2_000, "{label}: never finished");
            now += 10;
            if pool.is_empty() {
                now += 300;
                let step = watched.step(now, &Command::Tick);
                pool.extend(hear_wishes(std::slice::from_ref(&step)));
                continue;
            }
            let wish = pool.remove(rng.below(pool.len() as u64) as usize);
            let answer = match plan[wish.part.0 as usize] {
                Fate::NotHeard => WishAnswer::Failed(WishFailed::Unavailable),
                _ => WishAnswer::Heard {
                    text: Spoken::new(WORDS[wish.part.0 as usize % WORDS.len()].to_owned()),
                    confidence: None,
                    provisional: false,
                },
            };
            let step = watched.step(
                now,
                &Command::Result {
                    wish: wish.id,
                    answer,
                },
            );
            pool.extend(hear_wishes(std::slice::from_ref(&step)));
        }
        watched.observer.check_all_ended(count);
        let endings: Vec<(PartNo, &str)> = watched.observer.endings.clone();
        let expected: Vec<(PartNo, &str)> = plan
            .iter()
            .enumerate()
            .map(|(part, fate)| (PartNo(part as u32), fate.ending()))
            .collect();
        assert_eq!(endings, expected, "{label}: endings");
    }
}

/// Sends frames by index in an order, then the cut; returns the hearing wish made.
fn send_in_order(
    watched: &mut Watched,
    part: u32,
    start: u64,
    length: usize,
    order: &[usize],
) -> Vec<HearWish> {
    let all = frames(part, start, length);
    let mut steps = Vec::new();
    for index in order {
        steps.push(watched.step(0, &Command::Sound(all[*index].clone())));
    }
    steps.push(watched.step(0, &cut(part, start, length)));
    hear_wishes(&steps)
}

// covers: REQ-ORDER-002
#[test]
fn frames_in_every_order_fill_their_holes() {
    let length = 4 * FRAME;
    for order in permutations(4) {
        let label = format!("frames {order:?}");
        let mut watched = Watched::new(plain(), label.clone());
        let wishes = send_in_order(&mut watched, 0, 0, length, &order);
        assert_eq!(wishes.len(), 1, "{label}: heard at once, complete");
        assert_eq!(
            wishes[0].sound.samples(),
            tone(length, 0).as_slice(),
            "{label}"
        );
        watched.heard(100, wishes[0].id, "the water");
        let written = phrases(&watched.dictation);
        assert_eq!(written.len(), 1);
        assert!(written[0].gaps.is_empty(), "{label}: no gap");
    }
}

// covers: REQ-ORDER-002
#[test]
fn seeded_swapped_and_repeated_frames_lose_nothing() {
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let length = rng.between(1, 3 * SECOND as u64) as usize;
        let start = rng.between(0, 100_000);
        let count = length.div_ceil(FRAME);
        let mut order = shuffled(&mut rng, count);
        for _ in 0..rng.below(4) {
            let again = order[rng.below(order.len() as u64) as usize];
            let at = rng.below(order.len() as u64 + 1) as usize;
            order.insert(at, again);
        }
        let all = frames(0, start, length);
        let label = format!("seed {seed}: {order:?}");
        let mut watched = Watched::new(plain(), label.clone());
        let mut steps = Vec::new();
        let cut_at = rng.below(order.len() as u64 + 1) as usize;
        for (position, index) in order.iter().enumerate() {
            if position == cut_at {
                steps.push(watched.step(0, &cut(0, start, length)));
            }
            let step = watched.step(0, &Command::Sound(all[*index].clone()));
            assert!(
                matches!(step.answer, Answer::Taken | Answer::AlreadyHad),
                "{label}: {:?}",
                step.answer
            );
            steps.push(step);
        }
        if cut_at == order.len() {
            steps.push(watched.step(0, &cut(0, start, length)));
        }
        let wishes = hear_wishes(&steps);
        assert_eq!(wishes.len(), 1, "{label}: heard once");
        assert_eq!(
            wishes[0].sound.samples(),
            tone(length, 0).as_slice(),
            "{label}"
        );
        watched.heard(100, wishes[0].id, "water");
        assert!(phrases(&watched.dictation)[0].gaps.is_empty(), "{label}");
    }
}

/// The gaps of the dictation's phrases and parts not heard.
fn gaps(dictation: &Dictation) -> Vec<Gap> {
    dictation
        .events()
        .iter()
        .flat_map(|event| match &event.kind {
            EventKind::Phrase(phrase) => phrase.gaps.clone(),
            EventKind::NotHeard(not_heard) => not_heard.gaps.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn gap(from: u64, to: u64) -> Gap {
    Gap {
        from: SampleOffset(from),
        to: SampleOffset(to),
    }
}

/// Sends a part without some frames, waits `part_wait`, hears it; returns the hearing wish.
fn without_frames(watched: &mut Watched, start: u64, length: usize, lost: &[usize]) -> HearWish {
    let count = length.div_ceil(FRAME);
    let order: Vec<usize> = (0..count).filter(|index| !lost.contains(index)).collect();
    let wishes = send_in_order(watched, 0, start, length, &order);
    assert!(wishes.is_empty(), "not heard before its wait");
    let step = watched.step(1_499, &Command::Tick);
    assert!(
        hear_wishes(std::slice::from_ref(&step)).is_empty(),
        "waits 1500 ms"
    );
    let step = watched.step(1_500, &Command::Tick);
    let wishes = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(wishes.len(), 1, "heard once the wait is over");
    wishes[0].clone()
}

// covers: REQ-ORDER-003
#[test]
fn a_frame_lost_in_the_middle_is_reported_at_its_exact_samples() {
    let start = 48_000;
    let mut watched = Watched::new(plain(), "lost frame 4".to_owned());
    let wish = without_frames(&mut watched, start, SECOND, &[4]);
    let mut expected = tone(SECOND, 0);
    expected[4 * FRAME..5 * FRAME].fill(0);
    assert_eq!(
        wish.sound.samples(),
        expected.as_slice(),
        "silence in the hole only"
    );
    watched.heard(1_600, wish.id, "the water");
    assert_eq!(
        gaps(&watched.dictation),
        vec![gap(start + 6_400, start + 8_000)]
    );
}

// covers: REQ-ORDER-003
#[test]
fn lost_first_last_and_several_frames_are_each_reported_exactly() {
    let cases: Vec<(usize, Vec<usize>, Vec<(u64, u64)>)> = vec![
        (SECOND, vec![0], vec![(0, 1_600)]),
        (SECOND, vec![9], vec![(14_400, 16_000)]),
        (
            SECOND,
            vec![2, 3, 7],
            vec![(3_200, 6_400), (11_200, 12_800)],
        ),
        (15_000, vec![9], vec![(14_400, 15_000)]),
        (15_000, vec![1, 9], vec![(1_600, 3_200), (14_400, 15_000)]),
    ];
    for (length, lost, holes) in cases {
        let start = 7_777;
        let label = format!("{length} samples without {lost:?}");
        let mut watched = Watched::new(plain(), label.clone());
        let wish = without_frames(&mut watched, start, length, &lost);
        watched.heard(1_600, wish.id, "water");
        let expected: Vec<Gap> = holes
            .iter()
            .map(|(from, to)| gap(start + from, start + to))
            .collect();
        assert_eq!(gaps(&watched.dictation), expected, "{label}");
    }
}

/// The holes of `0..length` when frames `lost` never came, merged.
fn holes_of(length: usize, lost: &[usize]) -> Vec<(u64, u64)> {
    let mut holes: Vec<(u64, u64)> = Vec::new();
    for index in 0..length.div_ceil(FRAME) {
        if !lost.contains(&index) {
            continue;
        }
        let from = (index * FRAME) as u64;
        let to = ((index + 1) * FRAME).min(length) as u64;
        match holes.last_mut() {
            Some(last) if last.1 == from => last.1 = to,
            _ => holes.push((from, to)),
        }
    }
    holes
}

// covers: REQ-ORDER-003
#[test]
fn seeded_lost_frames_are_reported_at_their_exact_samples() {
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let length = rng.between(2 * FRAME as u64, 3 * SECOND as u64) as usize;
        let count = length.div_ceil(FRAME);
        let start = rng.between(0, 200_000);
        let mut lost: Vec<usize> = (0..count).filter(|_| rng.chance(300)).collect();
        if lost.len() == count {
            lost.pop();
        }
        let label = format!("seed {seed}: {length} samples at {start} without {lost:?}");
        let mut watched = Watched::new(plain(), label.clone());
        let order: Vec<usize> = shuffled(&mut rng, count)
            .into_iter()
            .filter(|index| !lost.contains(index))
            .collect();
        let mut wishes = send_in_order(&mut watched, 0, start, length, &order);
        if !lost.is_empty() {
            assert!(wishes.is_empty(), "{label}: heard before its wait");
            let step = watched.step(1_500, &Command::Tick);
            wishes = hear_wishes(std::slice::from_ref(&step));
        }
        assert_eq!(wishes.len(), 1, "{label}");
        let mut expected_sound = tone(length, 0);
        for (from, to) in holes_of(length, &lost) {
            expected_sound[from as usize..to as usize].fill(0);
        }
        assert_eq!(
            wishes[0].sound.samples(),
            expected_sound.as_slice(),
            "{label}"
        );
        watched.heard(1_600, wishes[0].id, "water");
        let expected: Vec<Gap> = holes_of(length, &lost)
            .into_iter()
            .map(|(from, to)| gap(start + from, start + to))
            .collect();
        assert_eq!(gaps(&watched.dictation), expected, "{label}");
    }
}

// covers: REQ-ORDER-003
#[test]
fn a_part_whose_sound_never_came_is_not_heard_and_names_the_whole_range() {
    let mut watched = Watched::new(plain(), "cut without sound".to_owned());
    watched.step(0, &cut(0, 5_000, SECOND));
    watched.step(1_500, &Command::Tick);
    let ended: Vec<&EventKind> = watched
        .dictation
        .events()
        .iter()
        .map(|event| &event.kind)
        .filter(|kind| matches!(kind, EventKind::NotHeard(_)))
        .collect();
    assert_eq!(ended.len(), 1);
    assert_eq!(
        gaps(&watched.dictation),
        vec![gap(5_000, 5_000 + SECOND as u64)]
    );
}

/// Everything a refused frame must leave as it was.
fn state(dictation: &Dictation) -> (Vec<u8>, Samples, usize, Durable) {
    (
        dictation.encoded().bytes().to_vec(),
        dictation.kept_sound(),
        dictation.waiting(),
        dictation.durable().clone(),
    )
}

// covers: REQ-ORDER-005
#[test]
fn a_client_that_keeps_its_sound_is_told_the_exact_offset_and_the_refused_frame_changes_nothing() {
    let mut watched = Watched::new(keeping(), "keeps sound".to_owned());
    let all = frames(0, 4_000, SECOND);
    for frame in &all[..2] {
        assert_eq!(
            watched.step(0, &Command::Sound(frame.clone())).answer,
            Answer::Taken
        );
    }
    for skipped in [3, 5, 9] {
        let before = state(&watched.dictation);
        let step = watched.step(10, &Command::Sound(all[skipped].clone()));
        let expected = Refused::Gap {
            expected: Samples(3_200),
        };
        assert_eq!(step.answer, Answer::Refused(expected), "frame {skipped}");
        assert!(step.events.is_empty() && step.wishes.is_empty());
        assert_eq!(
            state(&watched.dictation),
            before,
            "frame {skipped} changed something"
        );
    }
    let again = watched.step(20, &Command::Sound(all[3].clone()));
    assert_eq!(
        again.answer,
        Answer::Refused(Refused::Gap {
            expected: Samples(3_200)
        }),
        "the same frame is refused the same way"
    );
    let mut steps = Vec::new();
    for frame in &all[2..] {
        let step = watched.step(30, &Command::Sound(frame.clone()));
        assert_eq!(step.answer, Answer::Taken, "sent again from the offset");
        steps.push(step);
    }
    steps.push(watched.step(30, &cut(0, 4_000, SECOND)));
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 1);
    assert_eq!(wishes[0].sound.samples(), tone(SECOND, 0).as_slice());
    watched.heard(100, wishes[0].id, "water");
    assert!(gaps(&watched.dictation).is_empty());
}

// covers: REQ-ORDER-005
#[test]
fn a_new_part_that_does_not_start_at_zero_is_told_to_send_from_zero() {
    let mut watched = Watched::new(keeping(), "late start".to_owned());
    let all = frames(0, 0, SECOND);
    let before = state(&watched.dictation);
    let step = watched.step(0, &Command::Sound(all[2].clone()));
    assert_eq!(
        step.answer,
        Answer::Refused(Refused::Gap {
            expected: Samples(0)
        })
    );
    assert_eq!(state(&watched.dictation), before);
    let step = watched.step(0, &Command::Sound(all[0].clone()));
    assert_eq!(step.answer, Answer::Taken);
}

// covers: REQ-ORDER-005, REQ-ORDER-002
#[test]
fn seeded_clients_that_keep_their_sound_resend_from_the_offset_and_lose_nothing() {
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let length = rng.between(FRAME as u64, 3 * SECOND as u64) as usize;
        let start = rng.between(0, 50_000);
        let all = frames(0, start, length);
        let label = format!("seed {seed}");
        let mut watched = Watched::new(keeping(), label.clone());
        let mut queue: Vec<usize> = shuffled(&mut rng, all.len());
        let mut steps = Vec::new();
        let mut guard = 0;
        while let Some(index) = queue.first().copied() {
            guard += 1;
            assert!(guard < 10_000, "{label}: never complete");
            queue.remove(0);
            let before = state(&watched.dictation);
            let step = watched.step(0, &Command::Sound(all[index].clone()));
            match step.answer {
                Answer::Refused(Refused::Gap { expected }) => {
                    assert_eq!(
                        state(&watched.dictation),
                        before,
                        "{label}: refused changed"
                    );
                    assert_eq!(expected.0 % FRAME as u64, 0, "{label}: on a frame's edge");
                    assert!(
                        expected.0 < all[index].offset.0,
                        "{label}: before the frame"
                    );
                    let from = expected.0 as usize / FRAME;
                    let mut resend: Vec<usize> = (from..all.len()).collect();
                    resend.extend(queue.iter().copied());
                    queue = resend;
                }
                Answer::Taken | Answer::AlreadyHad => steps.push(step),
                other => panic!("{label}: {other:?}"),
            }
        }
        steps.push(watched.step(0, &cut(0, start, length)));
        let wishes = hear_wishes(&steps);
        assert_eq!(wishes.len(), 1, "{label}");
        assert_eq!(
            wishes[0].sound.samples(),
            tone(length, 0).as_slice(),
            "{label}"
        );
        watched.heard(100, wishes[0].id, "water");
        assert!(gaps(&watched.dictation).is_empty(), "{label}");
    }
}

/// The parts reported missing.
fn missing(dictation: &Dictation) -> Vec<Missing> {
    dictation
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Missing(missing) => Some(*missing),
            _ => None,
        })
        .collect()
}

// covers: REQ-ORDER-004, REQ-ORDER-001
#[test]
fn a_part_that_never_arrives_is_reported_with_its_samples_once_its_wait_is_over() {
    let mut watched = Watched::new(plain(), "part 1 never sent".to_owned());
    let first = hear_wishes(&watched.speak(0, 0, 0, SECOND));
    let third = hear_wishes(&watched.speak(0, 2, 40_000, SECOND));
    watched.heard(100, third[0].id, "dust");
    let step = watched.heard(200, first[0].id, "water");
    assert_eq!(step.events.len(), 1, "part 0 only");
    let step = watched.step(1_699, &Command::Tick);
    assert!(step.events.is_empty(), "part 1 is still waited for");
    let step = watched.step(1_700, &Command::Tick);
    let tags: Vec<u8> = step.events.iter().map(|event| event.kind.tag()).collect();
    assert_eq!(tags, vec![6, 3], "missing part 1, then phrase 2");
    assert_eq!(
        missing(&watched.dictation),
        vec![Missing {
            part: PartNo(1),
            last: PartNo(1),
            from: SampleOffset(16_000),
            to: Some(SampleOffset(40_000)),
        }]
    );
    let late = watched.speak(2_000, 1, 17_000, SECOND);
    let answers: Vec<Answer> = late.iter().map(|step| step.answer).collect();
    assert!(
        answers.iter().all(|a| *a == Answer::AlreadyHad),
        "{answers:?}"
    );
    let step = watched.step(10_000, &Command::Tick);
    assert!(step.events.is_empty());
    assert_eq!(missing(&watched.dictation).len(), 1, "reported once");
}

// covers: REQ-ORDER-004
#[test]
fn a_last_part_that_never_arrives_is_reported_at_stop_from_the_end_of_the_sound() {
    let mut watched = Watched::new(plain(), "last part never sent".to_owned());
    let first = hear_wishes(&watched.speak(0, 0, 3_000, SECOND));
    watched.heard(100, first[0].id, "water");
    watched.step(
        200,
        &Command::Stop {
            next_part: PartNo(2),
        },
    );
    watched.step(1_699, &Command::Tick);
    assert!(missing(&watched.dictation).is_empty(), "waited for");
    watched.step(1_700, &Command::Tick);
    assert_eq!(
        missing(&watched.dictation),
        vec![Missing {
            part: PartNo(1),
            last: PartNo(1),
            from: SampleOffset(19_000),
            to: None,
        }]
    );
    assert!(watched.dictation.is_finished());
}

// covers: REQ-ORDER-004
#[test]
fn a_part_that_arrives_within_its_wait_is_heard_not_reported() {
    let mut watched = Watched::new(plain(), "part 1 late".to_owned());
    let first = hear_wishes(&watched.speak(0, 0, 0, SECOND));
    let third = hear_wishes(&watched.speak(0, 2, 40_000, SECOND));
    watched.heard(100, first[0].id, "water");
    watched.heard(100, third[0].id, "dust");
    let second = hear_wishes(&watched.speak(1_500, 1, 20_000, SECOND));
    watched.heard(1_550, second[0].id, "small");
    assert!(missing(&watched.dictation).is_empty());
    assert_eq!(texts(&watched.dictation), vec!["water", "small", "dust"]);
}

// covers: REQ-ORDER-004
#[test]
fn a_run_of_missing_parts_is_reported_once_in_order() {
    let mut watched = Watched::new(plain(), "parts 1 and 2 never sent".to_owned());
    let first = hear_wishes(&watched.speak(0, 0, 0, SECOND));
    let last = hear_wishes(&watched.speak(0, 3, 80_000, SECOND));
    watched.heard(100, last[0].id, "dust");
    watched.heard(100, first[0].id, "water");
    for at in (200..10_000).step_by(250) {
        watched.step(at, &Command::Tick);
    }
    let found = missing(&watched.dictation);
    assert_eq!(found.len(), 1, "one event for the whole run");
    assert_eq!((found[0].part, found[0].last), (PartNo(1), PartNo(2)));
    assert_eq!(found[0].from, SampleOffset(16_000));
    assert_eq!(found[0].to, Some(SampleOffset(80_000)));
    assert_eq!(texts(&watched.dictation), vec!["water", "dust"]);
}

// Deliberate break: in crates/shruti-core/src/sound/store.rs, report gaps on the part's own clock
// instead of the dictation's, forgetting the part's first sample:
//   sed -i 's/SampleOffset(slot.start.0.saturating_add(offset))/SampleOffset(offset)/'
//       crates/shruti-core/src/sound/store.rs
// Verified: `a_frame_lost_in_the_middle_is_reported_at_its_exact_samples` fails (gap at 6400..8000
// instead of 54400..56000), and three more gap tests fail with it.
