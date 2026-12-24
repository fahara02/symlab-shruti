//! A whole bench with shruti-hear's scripted recognisers: a manifest of clips in two languages,
//! three recognisers that hear well, drop a "not", or fail, timed on a fake clock.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use shruti_bench::manifest::Format;
use shruti_bench::wav::{Sound, write_wav};
use shruti_bench::{Bench, Entrant, Manifest, Outcome, Report, Row, run};
use shruti_core::DurationMs;
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{FakeClock, HearFailure, Heard, Recognise, Request};

const MANIFEST: &str = r#"
[bench]
budget_ms = 4000

[[languages]]
code = "en"
decisive = ["left", "right", "not", "no"]
equivalents = [["18", "eighteen"]]

[[languages]]
code = "bn"
decisive = ["na"]

[[clips]]
name = "valve"
sound = "two-seconds.wav"
language = "en"
said = "The valve is not open."

[[clips]]
name = "gate"
sound = "one-second.wav"
language = "en"
said = "Turn left at gate 18"

[[clips]]
name = "eight-k"
sound = "eight-k.wav"
language = "bn"
said = "ami na"
"#;

fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let (length, rate_hz) = match path.to_str().unwrap() {
        "two-seconds.wav" => (32_000, 16_000),
        "one-second.wav" => (16_000, 16_000),
        "eight-k.wav" => (8_000, 8_000),
        _ => return Err(std::io::ErrorKind::NotFound.into()),
    };
    Ok(write_wav(&Sound {
        samples: vec![100; length],
        rate_hz,
    }))
}

fn bench() -> Bench {
    let manifest = Manifest::parse(MANIFEST, Format::Toml).unwrap();
    Bench::check(&manifest, &read).unwrap()
}

fn english_only(mut entrant: Entrant) -> Entrant {
    entrant.languages = Some(BTreeSet::from(["en".to_owned()]));
    entrant
}

/// A recogniser that keeps the rate and length of what it was given.
struct Recording(Arc<Mutex<Vec<(u32, usize)>>>);

impl Recognise for Recording {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.0
            .lock()
            .unwrap()
            .push((request.sample_rate.0, request.sound.len()));
        Ok(Heard {
            text: shruti_core::Spoken::new("ami na".to_owned()),
            confidence: None,
        })
    }
}

/// Three recognisers on one clock: one hears well, one drops a "not", one fails.
fn three(clock: &FakeClock) -> [Entrant; 3] {
    let good = ScriptedRecogniser::new(vec![
        Scripted::text("the valve is not open").taking(DurationMs(400)),
        Scripted::text("turn left at gate eighteen").taking(DurationMs(300)),
    ]);
    let drops_not = ScriptedRecogniser::new(vec![
        Scripted::text("the valve is open").taking(DurationMs(100)),
        Scripted::text("turn left at gate 18").taking(DurationMs(50)),
    ]);
    let failing = ScriptedRecogniser::new(vec![
        Scripted::failure(HearFailure::Refused),
        Scripted::text("late").taking(DurationMs(9_000)),
    ]);
    [
        english_only(Entrant::new("good", 4_000, Box::new(good.on(clock)))),
        english_only(Entrant::new(
            "drops-not",
            4_000,
            Box::new(drops_not.on(clock)),
        )),
        english_only(Entrant::new("failing", 4_000, Box::new(failing.on(clock)))),
    ]
}

fn three_report() -> Report {
    let clock = FakeClock::default();
    let report = run(&bench(), &mut three(&clock), &clock);
    assert_eq!(report.hearings.len(), 6, "english clips only");
    report
}

fn row<'a>(report: &'a Report, name: &str) -> &'a Row {
    report
        .rows
        .iter()
        .find(|row| row.recogniser == name)
        .unwrap()
}

// covers: REQ-BENCH-003, REQ-BENCH-005
#[test]
fn a_good_hearing_has_no_error_and_its_time_per_second() {
    let report = three_report();
    let good = row(&report, "good");
    assert_eq!(
        good.counts.errors(),
        0,
        "case, punctuation and equivalents are not errors"
    );
    assert_eq!(good.counts.reference_words, 10);
    assert_eq!(good.counts.decisive_words, 3, "not, left, 18");
    // 400 ms for 2 s, 300 ms for 1 s.
    assert_eq!(
        (good.ms_per_second_mean, good.ms_per_second_p95),
        (Some(250), Some(300))
    );
}

// covers: REQ-BENCH-002, REQ-BENCH-004
#[test]
fn a_dropped_not_is_counted_as_a_decisive_deletion() {
    let report = three_report();
    let drops = row(&report, "drops-not");
    assert_eq!(drops.counts.deletions, 1);
    assert_eq!(drops.counts.decisive_deletions, 1);
    assert_eq!(drops.word_error_permille, Some(100));
    assert_eq!(drops.decisive_error_permille, Some(333));
    assert_eq!(drops.decisive_deletion_permille, Some(333));
}

// covers: REQ-BENCH-005
#[test]
fn refusals_and_timeouts_are_counted_and_lose_their_words() {
    let report = three_report();
    let failing = row(&report, "failing");
    assert_eq!(
        (failing.heard, failing.refused, failing.timed_out),
        (0, 1, 1)
    );
    assert_eq!(
        failing.counts.deletions, 10,
        "a failure loses every word said"
    );
    assert_eq!(failing.ms_per_second_mean, None);
    let timed_out = &report.hearings[5];
    assert_eq!(timed_out.outcome, Outcome::Failed(HearFailure::TimedOut));
    assert_eq!(
        timed_out.took_ms, 4_000,
        "the fake clock moved by the budget"
    );
}

// covers: REQ-BENCH-007
#[test]
fn the_order_puts_a_dropped_not_below_a_good_hearing_and_failures_last() {
    let report = three_report();
    assert_eq!(report.order["en"], ["good", "drops-not", "failing"]);
}

// covers: REQ-BENCH-001
#[test]
fn a_clip_is_given_at_the_rate_the_recogniser_takes() {
    let given = Arc::new(Mutex::new(Vec::new()));
    let mut entrant = Entrant::new("recording", 1_000, Box::new(Recording(Arc::clone(&given))));
    entrant.languages = Some(BTreeSet::from(["bn".to_owned()]));
    let report = run(&bench(), &mut [entrant], &FakeClock::default());
    assert_eq!(
        *given.lock().unwrap(),
        [(16_000, 16_000)],
        "8 kHz second at 16 kHz"
    );
    assert_eq!(report.rows[0].language, "bn");
    assert_eq!(report.rows[0].counts.errors(), 0);
    assert_eq!(report.rows[0].counts.decisive_words, 1);
}

// covers: REQ-BENCH-008
#[test]
fn the_report_holds_no_text_said_or_heard() {
    let clock = FakeClock::default();
    let fake = ScriptedRecogniser::new(vec![Scripted::text("purple elephant words")]).on(&clock);
    let mut entrants = [Entrant::new("fake", 1_000, Box::new(fake))];
    let report = run(&bench(), &mut entrants, &clock);
    let everything = format!("{}\n{}\n{report:?}", report.table(), report.json().unwrap());
    for word in ["Turn", "open", "ami", "purple", "elephant"] {
        assert!(!everything.contains(word), "{word} shown");
    }
    assert!(everything.contains("order for bn: fake"));
}
