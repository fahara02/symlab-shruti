//! Measurements for the README: time per command, the placement check per 1000 words and at the
//! largest dictation, memory per dictation, and simulator speed. Not part of the check; run with
//! `cargo test --release -p shruti-core --test measure -- --ignored --nocapture`.
// DEV-001: a counting allocator in a test needs unsafe; it only forwards to System.
#![allow(unsafe_code)]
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
#![allow(clippy::too_many_lines, clippy::print_stdout, clippy::float_arithmetic)]

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use shruti_core::*;
use support::setup::*;

/// Counts bytes in use, to measure a dictation's memory.
struct Counting;

static IN_USE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards every call to the system allocator and only counts sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        IN_USE.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller's contract is passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        IN_USE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller's contract is passed on unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn percentiles(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |share: f64| times[((times.len() as f64 * share) as usize).min(times.len() - 1)];
    format!(
        "n={} p50={:.2} µs p99={:.2} µs max={:.2} µs",
        times.len(),
        at(0.5).as_secs_f64() * 1e6,
        at(0.99).as_secs_f64() * 1e6,
        times[times.len() - 1].as_secs_f64() * 1e6
    )
}

/// A dictation with live words and placement off, so a step is the core's own work.
fn quiet() -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
    })
    .0
}

#[test]
#[ignore = "measurement"]
fn time_per_sound_cut_and_tick_command() {
    let mut dictation = quiet();
    let (mut sound, mut cuts, mut ticks) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    for part in 0..2_000_u32 {
        let start = u64::from(part) * 64_000;
        for frame in frames(part, start, 32_000) {
            at += 100;
            let began = Instant::now();
            dictation.step(TimeMs(at), &Command::Sound(frame));
            sound.push(began.elapsed());
        }
        let cut = Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(32_000),
            voiced: true,
        };
        let began = Instant::now();
        let step = dictation.step(TimeMs(at), &cut);
        cuts.push(began.elapsed());
        for wish in hear_wishes(&[step]) {
            heard(&mut dictation, at, wish.id, "a few heard words here");
        }
        let began = Instant::now();
        dictation.step(TimeMs(at), &Command::Tick);
        ticks.push(began.elapsed());
    }
    println!("sound frame (1600 samples): {}", percentiles(sound));
    println!(
        "cut (part of 2 s, hearing wish made): {}",
        percentiles(cuts)
    );
    println!("tick: {}", percentiles(ticks));
}

/// A dictation with `phrases` phrases of `words` words each, and its last placement wish.
fn dictation_with_words(phrases: u32, words: usize) -> (Dictation, WishId) {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.limits.parts_max = 100_000;
        draft.limits.events_max = 10_000_000;
        draft.limits.part_words_max = 4_000;
        draft.limits.words_per_second_max = 100;
    });
    let text = (0..words)
        .map(|index| format!("w{index}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut place = None;
    for part in 0..phrases {
        let start = u64::from(part) * 64_000;
        let steps = speak(&mut dictation, u64::from(part), part, start, 32_000);
        for wish in hear_wishes(&steps) {
            let step = heard(&mut dictation, u64::from(part), wish.id, &text);
            place = place_wishes(&[step]).pop().map(|wish| wish.id).or(place);
        }
    }
    (dictation, place.expect("a placement wish"))
}

#[test]
#[ignore = "measurement"]
fn placement_check_per_thousand_words_and_at_the_largest_dictation() {
    for (phrases, words) in [(100_u32, 10_usize), (1_000, 10), (2_000, 100)] {
        let (mut dictation, wish) = dictation_with_words(phrases, words);
        let proposal = place_everything(dictation.board());
        let total = u64::from(phrases) * words as u64;
        let began = Instant::now();
        let step = dictation.step(
            TimeMs(1_000_000),
            &Command::Result {
                wish,
                answer: WishAnswer::Placed(proposal),
            },
        );
        let took = began.elapsed();
        assert_eq!(step.answer, Answer::Taken);
        let per_thousand = took.as_secs_f64() * 1e6 * 1000.0 / total as f64;
        println!(
            "placement of {total} words: {:.0} µs, {per_thousand:.0} µs per 1000 words",
            took.as_secs_f64() * 1e6
        );
    }
}

#[test]
#[ignore = "measurement"]
fn memory_per_dictation_with_sixty_seconds_of_waiting_sound() {
    let before = IN_USE.load(Ordering::Relaxed);
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.placement = false;
        draft.limits.part_budget_ms = 120_000;
        for recogniser in &mut draft.recognisers {
            recogniser.answer_budget_ms = Some(120_000);
        }
    });
    let started = IN_USE.load(Ordering::Relaxed) - before;
    let mut at = 0;
    for part in 0..4_u32 {
        let start = u64::from(part) * 300_000;
        for frame in frames(part, start, 15 * 16_000) {
            at += 100;
            dictation.step(TimeMs(at), &Command::Sound(frame));
        }
    }
    let waiting = IN_USE.load(Ordering::Relaxed) - before;
    println!(
        "one dictation: {:.2} MB reserved at start, {:.2} MB with 60 s of sound waiting \
         (kept {} samples)",
        started as f64 / 1e6,
        waiting as f64 / 1e6,
        dictation.kept_sound().0
    );
}

#[test]
#[ignore = "measurement"]
fn simulator_speed() {
    let began = Instant::now();
    let mut steps = 0;
    for seed in 0..2_000 {
        steps += support::world::World::new(seed, 0).run().steps;
    }
    let took = began.elapsed().as_secs_f64();
    println!(
        "simulator: 2000 dictations, {steps} steps in {took:.2} s: \
         {:.0} dictations/s, {:.0} steps/s",
        2000.0 / took,
        steps as f64 / took
    );
}
