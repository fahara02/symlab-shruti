//! Guarantee 11, Bounded: memory, waiting time, queues, retries and requests per phrase all have
//! a limit, and a limit reached is a typed answer. This file sets small limits and runs into
//! each one, checks that a refused frame changes nothing and can be sent again, that every wish
//! ends at its moment, and counts the allocations a sound frame makes after start.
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
// DEV-001: a counting allocator in a test needs unsafe; it only forwards to System.
#![allow(unsafe_code)]

#[path = "../support/mod.rs"]
mod support;

use std::alloc::{GlobalAlloc, Layout as MemoryLayout, System};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// Counts the allocations of the thread that makes them; everything else goes to `System`.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn count_one() {
    ALLOCATIONS
        .try_with(|count| count.set(count.get() + 1))
        .unwrap_or(());
}

fn allocations() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

// SAFETY: every call is forwarded unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: MemoryLayout) -> *mut u8 {
        count_one();
        // SAFETY: the caller's contract is passed on as it is.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: MemoryLayout) -> *mut u8 {
        count_one();
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: MemoryLayout, new_size: usize) -> *mut u8 {
        count_one();
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: MemoryLayout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;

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

    fn send(&mut self, at: u64, command: &Command) -> Step {
        let step = self.dictation.step(TimeMs(at), command);
        self.observer.see(&self.dictation, &step, true);
        step
    }

    fn frame(
        &mut self,
        at: u64,
        (part, start): (u32, u64),
        (offset, length): (u64, usize),
    ) -> Step {
        let frame = Frame {
            part: PartNo(part),
            part_start: SampleOffset(start),
            offset: Samples(offset),
            pcm: tone(length, part as i16),
        };
        self.send(at, &Command::Sound(frame))
    }

    fn cut(&mut self, at: u64, (part, start): (u32, u64), length: u64) -> Step {
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(length),
            voiced: true,
        };
        self.send(at, &cut)
    }

    /// Sends a whole part and its cut; returns every step.
    fn speak(&mut self, at: u64, part: u32, length: usize) -> Vec<Step> {
        let start = u64::from(part) * 100_000;
        let mut steps: Vec<Step> = frames(part, start, length)
            .into_iter()
            .map(|frame| self.send(at, &Command::Sound(frame)))
            .collect();
        steps.push(self.cut(at, (part, start), length as u64));
        steps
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

    /// What a refusal must leave as it was, without the sound itself: cheap enough for every
    /// frame of a random run.
    fn light_snapshot(&self) -> (Durable, Samples, usize, usize) {
        (
            self.dictation.durable().clone(),
            self.dictation.kept_sound(),
            self.dictation.events().len(),
            self.dictation.waiting(),
        )
    }

    /// Everything a refusal must leave as it was.
    fn snapshot(&self) -> (Durable, Samples, usize, usize, String) {
        (
            self.dictation.durable().clone(),
            self.dictation.kept_sound(),
            self.dictation.events().len(),
            self.dictation.waiting(),
            format!("{:?}", self.dictation),
        )
    }
}

fn over(limit: &'static str) -> Answer {
    Answer::Refused(Refused::OverLimit { limit })
}

fn hears(step: &Step) -> Vec<HearWish> {
    hear_wishes(std::slice::from_ref(step))
}

fn places(step: &Step) -> Vec<PlaceWish> {
    place_wishes(std::slice::from_ref(step))
}

fn quiet(step: &Step) -> bool {
    step.events.is_empty()
        && step.wishes.is_empty()
        && step.notes.is_empty()
        && step.failures.is_empty()
        && step.live.is_empty()
}

/// Small sound limits: room for ten blocks of 100 ms.
fn small_sound(draft: &mut SettingsDraft) {
    draft.live_words = false;
    draft.placement = false;
    draft.limits.kept_sound_ms_max = 1_000;
    draft.limits.part_ms_max = 900;
    draft.limits.sound_block_ms = 100;
}

// covers: REQ-BOUND-001
#[test]
fn a_frame_over_the_sound_limit_is_refused_changes_nothing_and_can_be_sent_again() {
    let mut run = Run::new("kept sound", small_sound);
    let limit = Samples(SECOND as u64);
    for index in 0..5 {
        assert_eq!(
            run.frame(100, (0, 0), (index * 1_600, 1_600)).answer,
            Answer::Taken
        );
    }
    for index in 0..4 {
        let step = run.frame(100, (1, 100_000), (index * 1_600, 1_600));
        assert_eq!(step.answer, Answer::Taken);
    }
    assert_eq!(run.dictation.kept_sound(), Samples(9 * 1_600));
    let before = run.snapshot();
    let step = run.frame(100, (2, 200_000), (0, 3_200));
    assert_eq!(
        step.answer,
        over("kept_sound_ms_max"),
        "two blocks, one free"
    );
    assert!(quiet(&step), "a refusal makes nothing");
    assert_eq!(run.snapshot(), before, "the refused frame changed nothing");
    let step = run.frame(100, (2, 200_000), (0, 3_200));
    assert_eq!(
        step.answer,
        over("kept_sound_ms_max"),
        "the same answer again"
    );
    assert_eq!(run.snapshot(), before);
    assert_eq!(
        run.frame(100, (2, 200_000), (0, 1_600)).answer,
        Answer::Taken
    );
    assert_eq!(run.dictation.kept_sound(), limit, "exactly full");
    let before = run.snapshot();
    let step = run.frame(100, (1, 100_000), (4 * 1_600, 1));
    assert_eq!(step.answer, over("kept_sound_ms_max"), "even one sample");
    assert_eq!(run.snapshot(), before);
    let step = run.frame(100, (0, 0), (800, 800));
    assert_eq!(
        step.answer,
        Answer::AlreadyHad,
        "sound already held needs no room"
    );
    let step = run.cut(200, (0, 0), 5 * 1_600);
    let wish = hears(&step);
    assert_eq!(wish.len(), 1, "part 0 is being heard");
    assert_eq!(
        run.dictation.kept_sound(),
        limit,
        "its room is held while it is heard"
    );
    let before = run.snapshot();
    let step = run.frame(200, (2, 200_000), (1_600, 3_200));
    assert_eq!(step.answer, over("kept_sound_ms_max"), "still no room");
    assert_eq!(run.snapshot(), before);
    run.hear(200, wish[0].id, "the left");
    assert_eq!(
        run.dictation.kept_sound(),
        Samples(5 * 1_600),
        "heard: room given back"
    );
    let step = run.frame(200, (2, 200_000), (1_600, 3_200));
    assert_eq!(
        step.answer,
        Answer::Taken,
        "the refused frame is taken once there is room"
    );
    assert!(run.dictation.kept_sound() <= limit);
}

// covers: REQ-BOUND-001
#[test]
fn a_sound_limit_between_two_blocks_is_not_passed() {
    let mut run = Run::new("limit between blocks", |draft| {
        small_sound(draft);
        draft.limits.kept_sound_ms_max = 1_050;
    });
    let limit = Samples(16_800);
    let mut answers = Vec::new();
    for part in 0..3_u32 {
        for index in 0..4 {
            let step = run.frame(
                100,
                (part, u64::from(part) * 100_000),
                (index * 1_600, 1_600),
            );
            answers.push(step.answer);
            assert!(
                run.dictation.kept_sound() <= limit,
                "{:?}",
                run.dictation.kept_sound()
            );
        }
    }
    assert!(answers.contains(&over("kept_sound_ms_max")));
}

// covers: REQ-BOUND-001
#[test]
fn sound_held_by_parts_waiting_to_be_heard_counts_against_the_limit() {
    let mut run = Run::new("waiting parts", |draft| {
        small_sound(draft);
        draft.limits.part_wait_ms = 60_000;
    });
    // Part 0 has a hole and waits for it; part 1 is complete but waits for part 0's turn.
    run.frame(100, (0, 0), (0, 1_600));
    run.frame(100, (0, 0), (3_200, 1_600));
    run.cut(100, (0, 0), 4_800);
    for index in 0..7 {
        run.frame(100, (1, 100_000), (index * 1_600, 1_600));
    }
    assert_eq!(run.dictation.kept_sound(), Samples(9 * 1_600));
    let step = run.frame(100, (1, 100_000), (7 * 1_600, 3_200));
    assert_eq!(step.answer, over("kept_sound_ms_max"));
    assert!(run.dictation.kept_sound() <= Samples(SECOND as u64));
}

/// A random sequence of frames, cuts, discards, answers and moments against small limits.
fn random_sound_run(seed: u64) {
    let mut rng = Rng::new(seed);
    let mut pick = Rng::new(seed ^ 0xB0B);
    let label = format!("sound limit seed {seed}");
    let mut run = Run::new(&label, |draft| {
        draft.sample_rate_hz = *pick.pick(&[8_000, 16_000, 22_050, 48_000]);
        draft.keeps_sound = pick.chance(300);
        draft.live_words = pick.chance(300);
        draft.placement = pick.chance(300);
        let limits = &mut draft.limits;
        limits.sound_block_ms = pick.between(10, 200);
        limits.part_ms_max = pick.between(limits.sound_block_ms.max(500), 2_000);
        let least = (limits.part_ms_max + limits.sound_block_ms).max(1_000);
        limits.kept_sound_ms_max = pick.between(least, 3_200);
        limits.open_parts_max = pick.between(1, 8);
        limits.part_gaps_max = pick.between(1, 6);
        limits.part_wait_ms = pick.between(0, 2_000);
    });
    let settings = run.dictation.settings().clone();
    let rate = settings.sample_rate();
    let part_max = rate.samples_in(DurationMs(settings.limits().part_ms_max)).0;
    let open = settings.limits().open_parts_max as u32;
    let mut at = 0;
    let mut pending: Vec<HearWish> = Vec::new();
    for _ in 0..600 {
        at += rng.below(200);
        let next = run.dictation.next_commit().0;
        let part = next + rng.below(u64::from(open) + 1) as u32;
        let start = u64::from(part) * 1_000_000;
        let command = match rng.below(10) {
            0 => Command::Cut {
                part: PartNo(part),
                part_start: SampleOffset(start),
                length: Samples(rng.between(0, part_max + 10)),
                voiced: true,
            },
            1 => Command::Discard { part: PartNo(part) },
            2 if !pending.is_empty() => {
                let wish = pending.remove(rng.below(pending.len() as u64) as usize);
                Command::Result {
                    wish: wish.id,
                    answer: WishAnswer::Failed(WishFailed::Error),
                }
            }
            3 => Command::Tick,
            _ => Command::Sound(Frame {
                part: PartNo(part),
                part_start: SampleOffset(start),
                offset: Samples(rng.below(part_max / 37 + 1) * 37),
                pcm: tone(rng.between(1, 4_000) as usize, 3),
            }),
        };
        let is_sound = matches!(command, Command::Sound(_));
        if is_sound {
            // Let the moment do its own work first, so that only the frame is judged.
            let step = run.send(at, &Command::Tick);
            pending.extend(hears(&step));
        }
        let before = run.light_snapshot();
        let step = run.send(at, &command);
        pending.extend(hears(&step));
        let refused = matches!(step.answer, Answer::Refused(refusal)
            if refusal != Refused::OverLimit { limit: "part_ms_max" });
        if is_sound && refused {
            assert!(quiet(&step), "{label}: a refused frame makes nothing");
            assert_eq!(
                run.light_snapshot(),
                before,
                "{label}: a refused frame changed something"
            );
            let again = run.send(at, &command);
            assert_eq!(
                again.answer, step.answer,
                "{label}: a refusal is repeatable"
            );
            assert_eq!(
                run.light_snapshot(),
                before,
                "{label}: a refused frame changed something"
            );
        }
    }
}

// covers: REQ-BOUND-001
#[test]
fn sound_held_never_passes_its_limit_whatever_frames_come() {
    for seed in seeds(60) {
        random_sound_run(seed);
    }
}

// covers: REQ-BOUND-002
#[test]
fn open_parts_over_their_limit_are_refused_by_name() {
    let mut run = Run::new("open parts", |draft| {
        draft.live_words = false;
        draft.limits.open_parts_max = 2;
    });
    assert_eq!(run.frame(100, (0, 0), (0, 1_600)).answer, Answer::Taken);
    assert_eq!(
        run.frame(100, (1, 100_000), (0, 1_600)).answer,
        Answer::Taken
    );
    let before = run.snapshot();
    let step = run.frame(100, (2, 200_000), (0, 1_600));
    assert_eq!(step.answer, over("open_parts_max"));
    assert_eq!(
        run.cut(100, (2, 200_000), 1_600).answer,
        over("open_parts_max")
    );
    assert_eq!(
        run.send(100, &Command::Discard { part: PartNo(2) }).answer,
        over("open_parts_max")
    );
    assert_eq!(run.snapshot(), before);
    let wish = hears(&run.cut(100, (0, 0), 1_600));
    run.hear(200, wish[0].id, "the left");
    assert_eq!(run.dictation.next_commit(), PartNo(1));
    assert_eq!(
        run.frame(200, (2, 200_000), (0, 1_600)).answer,
        Answer::Taken
    );
}

// covers: REQ-BOUND-002
#[test]
fn parts_over_their_limit_are_refused_by_name() {
    let mut run = Run::new("parts", |draft| {
        draft.live_words = false;
        draft.limits.parts_max = 2;
    });
    for part in 0..2 {
        let wish = hears(run.speak(100, part, SECOND).last().unwrap());
        run.hear(200, wish[0].id, "the left");
    }
    let start = 200_000;
    assert_eq!(
        run.frame(300, (2, start), (0, 1_600)).answer,
        over("parts_max")
    );
    assert_eq!(run.cut(300, (2, start), 1_600).answer, over("parts_max"));
    let discard = run.send(300, &Command::Discard { part: PartNo(2) });
    assert_eq!(discard.answer, over("parts_max"));
    let huge = run.frame(300, (u32::MAX, start), (0, 1_600));
    assert_eq!(huge.answer, over("parts_max"));
}

// covers: REQ-BOUND-002
#[test]
fn a_part_over_its_longest_length_is_cut_and_refused_by_name() {
    let mut run = Run::new("part length", |draft| {
        draft.live_words = false;
        draft.limits.part_ms_max = 500;
    });
    for index in 0..5 {
        assert_eq!(
            run.frame(100, (0, 0), (index * 1_600, 1_600)).answer,
            Answer::Taken
        );
    }
    let step = run.frame(100, (0, 0), (8_000, 1));
    assert_eq!(step.answer, over("part_ms_max"));
    assert_eq!(
        step.notes,
        vec![Note::CutByEngine {
            part: PartNo(0),
            length: Samples(8_000)
        }]
    );
    assert_eq!(
        hears(&step).len(),
        1,
        "the part is heard at its longest length"
    );
    let step = run.cut(100, (1, 100_000), 8_001);
    assert_eq!(step.answer, over("part_ms_max"));
    let step = run.frame(100, (1, 100_000), (u64::MAX - 10, 1_600));
    assert_eq!(step.answer, over("part_ms_max"));
}

// covers: REQ-BOUND-002
#[test]
fn gaps_over_their_limit_are_refused_by_name() {
    let mut run = Run::new("gaps", |draft| {
        draft.live_words = false;
        draft.limits.part_gaps_max = 2;
    });
    for offset in [0, 3_200, 6_400] {
        assert_eq!(
            run.frame(100, (0, 0), (offset, 1_600)).answer,
            Answer::Taken
        );
    }
    let before = run.snapshot();
    let step = run.frame(100, (0, 0), (9_600, 1_600));
    assert_eq!(step.answer, over("part_gaps_max"));
    assert_eq!(run.snapshot(), before);
    let fill = run.frame(100, (0, 0), (1_600, 1_600));
    assert_eq!(
        fill.answer,
        Answer::Taken,
        "filling a hole needs no new room"
    );
    assert_eq!(run.frame(100, (0, 0), (9_600, 1_600)).answer, Answer::Taken);
}

// covers: REQ-BOUND-002
#[test]
fn commands_of_the_person_over_the_event_limit_are_refused_by_name() {
    let mut run = Run::new("events of the person", |draft| {
        draft.live_words = false;
        draft.limits.open_parts_max = 2;
        draft.limits.questions_max = 0;
        draft.limits.events_max = 16;
    });
    let fields = ["notes", "summary"];
    let mut refused = false;
    for index in 0..40 {
        let focus = Focus {
            field: Some(FieldId(fields[index % 2].to_owned())),
            row: 0,
            only: false,
        };
        let step = run.send(100, &Command::Focus(focus));
        if step.answer == over("events_max") {
            refused = true;
            assert!(quiet(&step));
        }
        assert!(
            run.dictation.events().len() <= 16,
            "no more events than allowed"
        );
    }
    assert!(refused, "the limit was reached and named");
}

/// A seeded dictation that speaks, disputes, places, edits and is rebuilt until its events
/// reach their limit; then it stops. Returns whether the limit was named in a refusal.
fn events_run(seed: u64) -> bool {
    let mut rng = Rng::new(seed);
    let label = format!("events seed {seed}");
    let events_max = 16 + rng.below(30);
    let mut run = Run::new(&label, |draft| {
        draft.live_words = false;
        draft.second_hearing = true;
        draft.limits.open_parts_max = 2;
        draft.limits.questions_max = 2;
        draft.limits.events_max = events_max;
    });
    let mut refused = false;
    let mut rebuilds = 0;
    let mut at = 0;
    let mut pending: Vec<Wish> = Vec::new();
    for part in 0..40_u32 {
        at += 100;
        let start = u64::from(part) * 100_000;
        let mut steps = Vec::new();
        for frame in frames(part, start, SECOND) {
            steps.push(run.send(at, &Command::Sound(frame)));
        }
        steps.push(run.cut(at, (part, start), SECOND as u64));
        let mut person = Vec::new();
        if rng.chance(300) {
            let field = FieldId((*rng.pick(&["notes", "summary"])).to_owned());
            let focus = Focus {
                field: Some(field),
                row: 0,
                only: false,
            };
            person.push(Command::Focus(focus));
        }
        if rng.chance(200) {
            person.push(Command::Pause);
            person.push(Command::Unpause);
        }
        if rng.chance(200) {
            person.push(Command::Undo { part: None });
        }
        for command in person {
            steps.push(run.send(at, &command));
        }
        for step in &steps {
            refused |= step.answer == over("events_max");
            pending.extend(step.wishes.iter().cloned());
        }
        let mut answered = 0;
        while let Some(wish) = pending.pop() {
            answered += 1;
            assert!(
                answered < 1_000,
                "{label}: the core keeps making wishes: {wish:?}"
            );
            let step = match wish {
                Wish::Hear(hear) => {
                    let text = if hear.second {
                        "the right side"
                    } else {
                        "the left side"
                    };
                    run.hear(at, hear.id, text)
                }
                Wish::Place(place) => {
                    let proposal = place_everything(run.dictation.board());
                    run.answer(at, place.id, WishAnswer::Placed(proposal))
                }
                Wish::ReadLive(_) | Wish::Forget(_) => continue,
            };
            refused |= step.answer == over("events_max");
            pending.extend(step.wishes.iter().cloned());
        }
        if rng.chance(100) {
            let events = run.dictation.events().to_vec();
            let (rebuilt, step) = Dictation::rebuild(events, TimeMs(at)).unwrap();
            run.dictation = rebuilt;
            run.observer.see(&run.dictation, &step, true);
            rebuilds += 1;
            pending.clear();
            for answer in 0..run.dictation.board().questions_asked {
                let reply = Command::Answer {
                    question: QuestionId(answer),
                    reply: Reply::Dismiss,
                };
                run.send(at, &reply);
            }
        }
        let allowed = events_max + 2 * rebuilds;
        let events = run.dictation.events().len() as u64;
        assert!(
            events <= allowed,
            "{label}: {events} events, {allowed} allowed"
        );
    }
    let next_part = run.dictation.next_commit();
    let step = run.send(at + 1, &Command::Stop { next_part });
    assert!(
        !matches!(step.answer, Answer::Refused(_)),
        "{label}: {:?}",
        step.answer
    );
    let mut moment = at + 1;
    while !run.dictation.is_finished() {
        moment += 1_000;
        assert!(moment < at + 200_000, "{label}: the dictation finishes");
        run.send(moment, &Command::Tick);
    }
    let allowed = events_max + 2 * rebuilds;
    let events = run.dictation.events().len() as u64;
    assert!(
        events <= allowed,
        "{label}: {events} events, {allowed} allowed at the end"
    );
    refused
}

// covers: REQ-BOUND-002
#[test]
fn events_never_pass_their_limit_whatever_is_said() {
    let mut refused = 0;
    for seed in seeds(60) {
        refused += u32::from(events_run(seed));
    }
    assert!(refused > 0, "the limit was reached and named");
}

/// A dictation with the phrase "the small round dust" of part 0 and the placement wish for it.
fn phrase_and_placement(label: &str, change: impl FnOnce(&mut SettingsDraft)) -> (Run, WishId) {
    let mut run = Run::new(label, |draft| {
        draft.live_words = false;
        change(draft);
    });
    let wish = hears(run.speak(100, 0, SECOND).last().unwrap());
    let step = run.hear(200, wish[0].id, "the small round dust");
    (run, places(&step)[0].id)
}

fn word(index: u32) -> Span {
    Span {
        source: Source::Part(PartNo(0)),
        words: WordRange {
            start: index,
            end: index + 1,
        },
    }
}

fn one_item(spans: Vec<Span>) -> ProposedItem {
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans,
    }
}

// covers: REQ-BOUND-002
#[test]
fn items_over_their_limit_are_refused_by_name() {
    let (mut run, wish) = phrase_and_placement("items", |draft| draft.limits.items_max = 3);
    let items = (0..4).map(|index| one_item(vec![word(index)])).collect();
    let step = run.answer(
        300,
        wish,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items,
        }),
    );
    let why = PlacementFault::TooMany;
    assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
    assert!(run.dictation.board().items.is_empty());
    let (mut run, wish) = phrase_and_placement("items", |draft| draft.limits.items_max = 4);
    let items = (0..4).map(|index| one_item(vec![word(index)])).collect();
    let step = run.answer(
        300,
        wish,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items,
        }),
    );
    assert!(step.failures.is_empty(), "at the limit is allowed");
    assert_eq!(run.dictation.board().items.len(), 4);
}

// covers: REQ-BOUND-002
#[test]
fn spans_over_their_limit_are_refused_by_name() {
    let (mut run, wish) = phrase_and_placement("spans", |draft| draft.limits.item_spans_max = 3);
    let item = one_item((0..4).map(word).collect());
    let step = run.answer(
        300,
        wish,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items: vec![item],
        }),
    );
    let why = PlacementFault::TooMany;
    assert_eq!(step.failures, vec![Failure::PlacementRefused { why }]);
    let (mut run, wish) = phrase_and_placement("spans", |draft| draft.limits.item_spans_max = 4);
    let item = one_item((0..4).map(word).collect());
    let step = run.answer(
        300,
        wish,
        WishAnswer::Placed(Proposal {
            forms: Vec::new(),
            items: vec![item],
        }),
    );
    assert!(step.failures.is_empty(), "at the limit is allowed");
}

// covers: REQ-BOUND-002
#[test]
fn answers_over_their_length_or_word_count_are_refused_by_name() {
    let mut run = Run::new("answer length", |draft| {
        draft.live_words = false;
        draft.limits.answer_chars_max = 16;
        draft.limits.part_words_max = 2;
    });
    let wish = hears(run.speak(100, 0, SECOND).last().unwrap());
    let step = run.hear(200, wish[0].id, "the left side no.");
    let fault = |why| Failure::AnswerRefused {
        part: PartNo(0),
        recogniser: RecogniserNo(0),
        why,
    };
    assert_eq!(step.failures, vec![fault(AnswerFault::TooLong)]);
    let local = hears(&step);
    let step = run.hear(300, local[0].id, "the left side");
    assert_eq!(
        step.failures,
        vec![Failure::AnswerRefused {
            part: PartNo(0),
            recogniser: RecogniserNo(1),
            why: AnswerFault::TooManyWords
        }]
    );
}

// covers: REQ-BOUND-002
#[test]
fn hearings_at_once_never_pass_their_limit() {
    let mut run = Run::new("parallel hearings", |draft| {
        draft.live_words = false;
        draft.placement = false;
        draft.limits.parallel_hearings_max = 1;
    });
    let mut wishes = Vec::new();
    for part in 0..4 {
        wishes.extend(hear_wishes(&run.speak(100, part, SECOND)));
        assert!(run.dictation.waiting() <= 1);
    }
    assert_eq!(wishes.len(), 1, "one hearing at a time");
    let mut heard = 0;
    while let Some(wish) = wishes.pop() {
        let step = run.hear(200, wish.id, "the left");
        heard += 1;
        assert!(run.dictation.waiting() <= 1);
        wishes.extend(hears(&step));
    }
    assert_eq!(heard, 4, "each part was heard in turn");
}

// covers: REQ-BOUND-002
#[test]
fn questions_never_pass_their_limit() {
    for limit in [0, 1, 2] {
        let mut run = Run::new(&format!("questions {limit}"), |draft| {
            draft.live_words = false;
            draft.second_hearing = true;
            draft.limits.questions_max = limit;
        });
        for part in 0..3 {
            let wishes = hear_wishes(&run.speak(u64::from(part) * 100, part, SECOND));
            assert_eq!(wishes.len(), 2, "two hearings at once");
            run.hear(400, wishes[0].id, "the left side no");
            run.hear(400, wishes[1].id, "the right side not");
            let asked = run.dictation.board().questions_asked;
            assert!(
                u64::from(asked) <= limit,
                "{asked} questions with a limit of {limit}"
            );
        }
    }
}

// covers: REQ-BOUND-002
#[test]
fn a_dispute_past_the_question_limit_still_shows_doubt() {
    let mut run = Run::new("question limit", |draft| {
        draft.live_words = false;
        draft.second_hearing = true;
        draft.limits.questions_max = 0;
    });
    let wishes = hear_wishes(&run.speak(100, 0, SECOND));
    run.hear(200, wishes[0].id, "the left side");
    let step = run.hear(200, wishes[1].id, "the right side");
    let source = run.dictation.board().sources.get(Source::Part(PartNo(0)));
    assert!(
        source.unwrap().doubtful || !step.failures.is_empty(),
        "the limit reached is a typed answer, and the words stay in doubt"
    );
}

// covers: REQ-BOUND-002
#[test]
fn every_limit_out_of_its_range_is_named_by_the_settings_check() {
    type Field = fn(&mut LimitsDraft) -> &mut u64;
    let limits: [(defaults::Bound, Field); 21] = [
        (defaults::KEPT_SOUND_MS_MAX, |l| &mut l.kept_sound_ms_max),
        (defaults::PART_MS_MAX, |l| &mut l.part_ms_max),
        (defaults::PART_BUDGET_MS, |l| &mut l.part_budget_ms),
        (defaults::PART_WAIT_MS, |l| &mut l.part_wait_ms),
        (defaults::LIVE_FIRST_MS, |l| &mut l.live_first_ms),
        (defaults::LIVE_EVERY_MS, |l| &mut l.live_every_ms),
        (defaults::LIVE_BUDGET_MS, |l| &mut l.live_budget_ms),
        (defaults::PLACE_BUDGET_MS, |l| &mut l.place_budget_ms),
        (defaults::OPEN_PARTS_MAX, |l| &mut l.open_parts_max),
        (defaults::PARALLEL_HEARINGS_MAX, |l| {
            &mut l.parallel_hearings_max
        }),
        (defaults::PARTS_MAX, |l| &mut l.parts_max),
        (defaults::ANSWER_CHARS_MAX, |l| &mut l.answer_chars_max),
        (defaults::WORDS_PER_SECOND_MAX, |l| {
            &mut l.words_per_second_max
        }),
        (defaults::WORDS_EXTRA_MAX, |l| &mut l.words_extra_max),
        (defaults::PART_WORDS_MAX, |l| &mut l.part_words_max),
        (defaults::ITEMS_MAX, |l| &mut l.items_max),
        (defaults::ITEM_SPANS_MAX, |l| &mut l.item_spans_max),
        (defaults::QUESTIONS_MAX, |l| &mut l.questions_max),
        (defaults::EVENTS_MAX, |l| &mut l.events_max),
        (defaults::PART_GAPS_MAX, |l| &mut l.part_gaps_max),
        (defaults::SOUND_BLOCK_MS, |l| &mut l.sound_block_ms),
    ];
    for (bound, field) in limits {
        let mut values = vec![bound.max + 1, u64::MAX];
        if bound.min > 0 {
            values.push(bound.min - 1);
        }
        for value in values {
            let mut draft = draft();
            *field(&mut draft.limits) = value;
            let problems = Settings::check(&draft).unwrap_err();
            let named = SettingsProblem::OutOfRange {
                name: bound.name,
                value,
            };
            assert!(
                problems.contains(&named),
                "{} = {value} is named",
                bound.name
            );
        }
        for value in [bound.min, bound.max] {
            let mut draft = draft();
            *field(&mut draft.limits) = value;
            if let Err(problems) = Settings::check(&draft) {
                let named = problems.iter().any(|problem| {
                    matches!(
                        problem,
                        SettingsProblem::OutOfRange { name, .. } if *name == bound.name
                    )
                });
                assert!(!named, "{} = {value} is within its range", bound.name);
            }
        }
    }
}

/// Wishes made, with the moment of the step that made them.
fn made(step: &Step, at: u64, into: &mut BTreeMap<WishId, (Wish, u64)>) {
    for wish in &step.wishes {
        let id = match wish {
            Wish::Hear(hear) => hear.id,
            Wish::ReadLive(live) => live.id,
            Wish::Place(place) => place.id,
            Wish::Forget(_) => continue,
        };
        into.insert(id, (wish.clone(), at));
    }
}

fn forgotten(step: &Step, into: &mut BTreeSet<WishId>) {
    for wish in &step.wishes {
        if let Wish::Forget(id) = wish {
            assert!(into.insert(*id), "a wish is forgotten once");
        }
    }
}

fn until_of(wish: &Wish) -> TimeMs {
    match wish {
        Wish::Hear(hear) => hear.until,
        Wish::ReadLive(live) => live.until,
        Wish::Place(place) => place.until,
        Wish::Forget(_) => TimeMs(0),
    }
}

// covers: REQ-BOUND-003
#[test]
fn every_wish_has_a_moment_after_which_it_is_no_longer_awaited() {
    let mut run = Run::new("every wish ends", |draft| draft.second_hearing = true);
    let limits = run.dictation.settings().limits().clone();
    let mut wishes = BTreeMap::new();
    let mut gone = BTreeSet::new();
    let mut answered = BTreeSet::new();
    let mut at = 1_000;
    for part in 0..3_u32 {
        at += 500;
        let start = u64::from(part) * 100_000;
        for frame in frames(part, start, 2 * SECOND) {
            let step = run.send(at, &Command::Sound(frame));
            made(&step, at, &mut wishes);
            forgotten(&step, &mut gone);
        }
        let step = run.cut(at, (part, start), 2 * SECOND as u64);
        made(&step, at, &mut wishes);
        forgotten(&step, &mut gone);
        if part == 0 {
            for wish in hears(&step) {
                let step = run.hear(at, wish.id, "the left side");
                answered.insert(wish.id);
                made(&step, at, &mut wishes);
                forgotten(&step, &mut gone);
            }
        }
    }
    assert!(
        wishes
            .values()
            .any(|(wish, _)| matches!(wish, Wish::ReadLive(_)))
    );
    assert!(
        wishes
            .values()
            .any(|(wish, _)| matches!(wish, Wish::Place(_)))
    );
    for (wish, made_at) in wishes.values() {
        let until = until_of(wish).0;
        assert!(until > *made_at, "{wish:?}: a wish has time to be answered");
        let budget = match wish {
            Wish::Hear(hear) => run
                .dictation
                .settings()
                .recogniser(hear.recogniser)
                .unwrap()
                .answer_budget()
                .0
                .min(limits.part_budget_ms),
            Wish::ReadLive(_) => limits.live_budget_ms,
            Wish::Place(_) => limits.place_budget_ms,
            Wish::Forget(_) => 0,
        };
        assert!(
            until <= made_at + budget,
            "{wish:?}: no longer than its budget"
        );
    }
    let last = wishes
        .values()
        .map(|(wish, _)| until_of(wish).0)
        .max()
        .unwrap();
    let mut moment = at;
    while moment < last + 60_000 {
        moment += 250;
        let step = run.send(moment, &Command::Tick);
        made(&step, moment, &mut wishes);
        forgotten(&step, &mut gone);
        for id in &gone {
            let (wish, _) = &wishes[id];
            assert!(
                until_of(wish).0 <= moment,
                "forgotten no earlier than its moment"
            );
        }
    }
    assert_eq!(run.dictation.waiting(), 0, "nothing is awaited for ever");
    for id in wishes.keys() {
        assert!(
            answered.contains(id) || gone.contains(id),
            "{id:?} was neither answered nor forgotten"
        );
    }
}

/// A random world that answers some wishes, late or never; checks that every wish was answered
/// in time or forgotten once the dictation finished.
fn every_wish_ends(seed: u64) {
    let mut rng = Rng::new(seed);
    let mut pick = Rng::new(seed ^ 0xFEED);
    let label = format!("wishes end, seed {seed}");
    let mut run = Run::new(&label, |draft| {
        draft.second_hearing = pick.chance(400);
        draft.live_words = pick.chance(600);
        draft.limits.part_wait_ms = pick.between(0, 2_000);
        draft.limits.live_budget_ms = pick.between(100, 3_000);
        draft.limits.place_budget_ms = pick.between(100, 8_000);
        draft.limits.part_budget_ms = pick.between(500, 15_000);
    });
    let mut wishes = BTreeMap::new();
    let mut gone = BTreeSet::new();
    let mut taken = BTreeSet::new();
    let mut queue: BTreeMap<(u64, u64), Command> = BTreeMap::new();
    let mut order = 0;
    let count = rng.between(1, 5) as u32;
    let mut at = 0;
    for part in 0..count {
        let start = u64::from(part) * 200_000;
        let length = rng.between(1, 30) as usize * FRAME;
        for frame in frames(part, start, length) {
            at += 100;
            if !rng.chance(50) {
                order += 1;
                queue.insert((at, order), Command::Sound(frame));
            }
        }
        order += 1;
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(length as u64),
            voiced: true,
        };
        queue.insert((at, order), cut);
    }
    order += 1;
    queue.insert(
        (at + 100, order),
        Command::Stop {
            next_part: PartNo(count),
        },
    );
    let mut moment = 0;
    while !run.dictation.is_finished() {
        assert!(moment < 500_000, "{label}: does not finish");
        let next = queue.first_key_value().map(|((when, _), _)| *when);
        let (when, command) = match next {
            Some(when) if when <= moment + 300 => {
                let ((when, _), command) = queue.pop_first().unwrap();
                (when.max(moment), command)
            }
            _ => (moment + 300, Command::Tick),
        };
        moment = when;
        let step = run.send(moment, &command);
        if let Command::Result { wish, .. } = &command {
            if step.answer == Answer::Taken {
                taken.insert(*wish);
            }
        }
        made(&step, moment, &mut wishes);
        forgotten(&step, &mut gone);
        for wish in &step.wishes {
            let (id, until, answer) = match wish {
                Wish::Hear(hear) => (hear.id, hear.until.0, heard("the left side no")),
                Wish::ReadLive(live) => (
                    live.id,
                    live.until.0,
                    WishAnswer::Live {
                        text: Spoken::new("the left".to_owned()),
                    },
                ),
                Wish::Place(place) => (
                    place.id,
                    place.until.0,
                    WishAnswer::Placed(place_everything(run.dictation.board())),
                ),
                Wish::Forget(_) => continue,
            };
            let when = match rng.below(4) {
                0 => continue,
                1 => until + rng.below(1_000),
                _ => moment + rng.below((until - moment).max(1)),
            };
            order += 1;
            queue.insert((when, order), Command::Result { wish: id, answer });
        }
    }
    assert_eq!(
        run.dictation.waiting(),
        0,
        "{label}: a wish outlived the dictation"
    );
    for (id, (wish, _)) in &wishes {
        assert!(
            taken.contains(id) || gone.contains(id),
            "{label}: {wish:?} was neither answered nor forgotten"
        );
    }
}

fn heard(text: &str) -> WishAnswer {
    WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        provisional: false,
    }
}

// covers: REQ-BOUND-003
#[test]
fn every_wish_is_answered_in_time_or_forgotten_whatever_the_world_does() {
    for seed in seeds(200) {
        every_wish_ends(seed);
    }
}

/// Sends frames one by one and counts what each step allocated; returns the counts.
fn allocations_per_frame(dictation: &mut Dictation, sent: &[Command]) -> Vec<u64> {
    let mut counts = Vec::with_capacity(sent.len());
    for (index, command) in sent.iter().enumerate() {
        let before = allocations();
        let step = dictation.step(TimeMs(100 + index as u64), command);
        let after = allocations();
        assert!(
            matches!(step.answer, Answer::Taken | Answer::AlreadyHad),
            "frame {index}: {:?}",
            step.answer
        );
        drop(step);
        counts.push(after - before);
    }
    counts
}

fn frame(part: u32, start: u64, offset: u64, length: usize) -> Command {
    Command::Sound(Frame {
        part: PartNo(part),
        part_start: SampleOffset(start),
        offset: Samples(offset),
        pcm: tone(length, 5),
    })
}

// covers: REQ-BOUND-004
#[test]
fn counting_allocations_sees_what_the_core_allocates() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    let before = allocations();
    let step = dictation.step(
        TimeMs(100),
        &Command::Language {
            code: "bn".to_owned(),
        },
    );
    let after = allocations();
    assert_eq!(step.answer, Answer::Taken);
    assert!(
        after > before,
        "the counter counts this thread's allocations"
    );
}

// covers: REQ-BOUND-004
#[test]
fn a_sound_frame_allocates_only_when_the_room_for_sound_grows() {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
    });
    let sent = vec![
        // The first frame of a new part, then a frame in a new block.
        frame(0, 0, 0, 1_600),
        frame(0, 0, 1_600, 1_600),
        // Half frames: the second only fills a block already taken.
        frame(0, 0, 3_200, 800),
        frame(0, 0, 4_000, 800),
        // A frame doubled, and one after a hole that fills its block later.
        frame(0, 0, 4_000, 800),
        frame(0, 0, 8_000, 800),
        frame(0, 0, 4_800, 3_200),
        // The first frame of a second part.
        frame(1, 100_000, 0, 1_600),
    ];
    let counts = allocations_per_frame(&mut dictation, &sent);
    // Only the room for sound may grow, once at a time, by doubling: a frame that fills a block
    // already taken, or a frame sent twice, allocates nothing.
    assert!(counts.iter().all(|count| *count <= 1), "{counts:?}");
    assert_eq!((counts[3], counts[4]), (0, 0), "{counts:?}");
    let blocks = 60_000 / 100;
    let doublings = u64::BITS - (blocks as u64).leading_zeros();
    let total: u64 = counts.iter().sum();
    assert!(total <= u64::from(doublings) + 1, "{counts:?}");
}

// covers: REQ-BOUND-004, REQ-PERF-004
#[test]
fn the_room_for_sound_is_made_as_needed_and_reused() {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
    });
    // Ten parts of 1 s, each heard before the next: the room made for the first is reused.
    let mut counts = Vec::new();
    for part in 0..10_u32 {
        let start = u64::from(part) * 64_000;
        let sent: Vec<Command> = frames(part, start, 16_000)
            .into_iter()
            .map(Command::Sound)
            .collect();
        counts.push(
            allocations_per_frame(&mut dictation, &sent)
                .iter()
                .sum::<u64>(),
        );
        let steps = vec![dictation.step(
            TimeMs(u64::from(part) * 2_000 + 1_000),
            &Command::Cut {
                part: PartNo(part),
                part_start: SampleOffset(start),
                length: Samples(16_000),
                voiced: true,
            },
        )];
        for wish in hear_wishes(&steps) {
            let answer = heard("a few words");
            let result = Command::Result {
                wish: wish.id,
                answer,
            };
            dictation.step(TimeMs(u64::from(part) * 2_000 + 1_100), &result);
        }
        assert_eq!(dictation.kept_sound(), Samples(0));
    }
    assert!(counts[0] > 0, "{counts:?}");
    assert!(counts[1..].iter().all(|count| *count == 0), "{counts:?}");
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

// Deliberate break: in crates/shruti-core/src/sound/store.rs, `judge_room`, drop the room check
// (`if blocks_needed(slot, frame, self.pool.block_len()) > self.pool.free_count() {` becomes
// `if false {`). A frame with no room is then taken and loses its samples silently:
// `a_frame_over_the_sound_limit_is_refused_changes_nothing_and_can_be_sent_again` fails.
