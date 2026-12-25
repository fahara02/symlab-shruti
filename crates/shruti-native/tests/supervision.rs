//! Supervision with a fake worker that crashes, aborts, hangs and answers garbage: each fault
//! comes back as a failure in time, and the next clip is heard by a new worker. No model needed.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::print_stderr,
    missing_docs,
    unused_results
)]

use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::contract::{ContractInput, DEADLINE_SLACK_MS, check};
use shruti_hear::{HearFailure, Recognise, Request, SystemClock};
use shruti_native::{NativeRecogniser, Supervision, WorkerCommand};

const FAKE: &str = env!("CARGO_BIN_EXE_shruti-fake-worker");
static SECOND: [i16; 16_000] = [100; 16_000];

fn fake(behaviour: &str) -> NativeRecogniser {
    fake_with(&[behaviour], quick())
}

fn fake_with(arguments: &[&str], supervision: Supervision) -> NativeRecogniser {
    NativeRecogniser::start(WorkerCommand::new(FAKE, arguments), supervision)
}

fn quick() -> Supervision {
    Supervision {
        start_budget: Duration::from_secs(5),
        starts_max: 10,
        start_window: Duration::from_secs(60),
        stop_grace: Duration::from_millis(100),
    }
}

fn request(budget_ms: u64) -> Request<'static> {
    Request::new(&SECOND, SampleRate(16_000), "en", DurationMs(budget_ms))
}

/// Hears once and says how long it took.
fn timed(recogniser: &mut NativeRecogniser, budget_ms: u64) -> (Result<String, HearFailure>, u64) {
    let started = Instant::now();
    let heard = recogniser.hear(&request(budget_ms));
    let took = u64::try_from(started.elapsed().as_millis()).unwrap();
    (heard.map(|heard| heard.text.as_str().to_owned()), took)
}

#[test]
fn an_echoing_worker_hears_and_keeps_the_contract() {
    let mut recogniser = fake("echo");
    let started = recogniser.wait_ready(Duration::from_secs(5)).unwrap();
    eprintln!("fake worker ready after {} ms", started.as_millis());
    let (heard, _) = timed(&mut recogniser, 2_000);
    assert_eq!(heard.unwrap(), "heard 16000 samples");
    let input = ContractInput::new(SECOND.to_vec(), SampleRate(16_000), "en");
    assert_eq!(check(&mut recogniser, &SystemClock::new(), &input), Ok(()));
    // The contract's tiny budget may end one worker; each such end starts the next.
    let counts = recogniser.counts();
    assert_eq!(counts.starts, 1 + counts.hangs);
}

#[test]
fn an_empty_clip_is_refused_before_the_worker() {
    let mut recogniser = fake("crash");
    let empty = {
        let mut changed = request(1_000);
        changed.sound = &[];
        changed
    };
    assert_eq!(recogniser.hear(&empty), Err(HearFailure::EmptyClip));
    assert_eq!(recogniser.counts().crashes, 0);
}

/// A temporary marker file of its own for each behaviour, so tests running at once do not meet.
fn marker(behaviour: &str) -> std::path::PathBuf {
    let marker = std::env::temp_dir().join(format!("shruti-{behaviour}-{}", std::process::id()));
    let _gone = std::fs::remove_file(&marker);
    marker
}

/// The first clip fails as `expected` within its budget; a new worker is ready soon after.
fn fails_then_recovers(behaviour: &str, expected: HearFailure, budget_ms: u64) -> NativeRecogniser {
    let marker = marker(behaviour);
    let marker_text = marker.to_str().unwrap().to_owned();
    let mut recogniser = fake_with(&[behaviour, &marker_text], quick());
    recogniser.wait_ready(Duration::from_secs(5)).unwrap();
    let (heard, took) = timed(&mut recogniser, budget_ms);
    assert_eq!(heard, Err(expected), "{behaviour}");
    assert!(
        took <= budget_ms + DEADLINE_SLACK_MS,
        "{behaviour} took {took} ms"
    );
    let restarted = Instant::now();
    let ready = recogniser.wait_ready(Duration::from_secs(5));
    let restart_ms = restarted.elapsed().as_millis();
    eprintln!("{behaviour}: failed after {took} ms, next worker ready {restart_ms} ms later");
    assert!(ready.is_ok(), "{behaviour}: a new worker starts");
    let _gone = std::fs::remove_file(&marker);
    recogniser
}

#[test]
fn a_crash_is_a_failure_and_the_next_worker_hears() {
    let mut recogniser = fails_then_recovers("crash-once", HearFailure::Crashed, 2_000);
    let (heard, _) = timed(&mut recogniser, 2_000);
    assert_eq!(heard.unwrap(), "heard 16000 samples");
    assert_eq!(recogniser.counts().crashes, 1);
}

#[test]
fn a_crashing_worker_is_answered_as_crashed() {
    let _recogniser = fails_then_recovers("crash", HearFailure::Crashed, 2_000);
}

#[test]
fn an_abort_is_a_failure() {
    let _recogniser = fails_then_recovers("abort", HearFailure::Crashed, 2_000);
}

#[test]
fn a_hang_is_cut_at_the_deadline() {
    let _recogniser = fails_then_recovers("hang", HearFailure::TimedOut, 300);
}

#[test]
fn garbage_is_a_broken_answer() {
    let _recogniser = fails_then_recovers("garbage", HearFailure::Broken, 2_000);
}

#[test]
fn an_answer_to_another_job_is_a_broken_answer() {
    let _recogniser = fails_then_recovers("wrong-id", HearFailure::Broken, 2_000);
}

#[test]
fn a_worker_that_prints_before_ready_is_replaced() {
    let mut recogniser = fake("noisy-start");
    let (heard, _) = timed(&mut recogniser, 2_000);
    assert_eq!(heard, Err(HearFailure::Broken));
    assert_eq!(recogniser.counts().broken, 1);
}

#[test]
fn restarts_are_bounded() {
    let supervision = Supervision {
        starts_max: 3,
        ..quick()
    };
    let mut recogniser = fake_with(&["no-start"], supervision);
    for _ in 0..6 {
        let (heard, took) = timed(&mut recogniser, 1_000);
        assert!(heard.is_err());
        assert!(took <= 1_000 + DEADLINE_SLACK_MS);
    }
    let counts = recogniser.counts();
    assert_eq!(counts.starts, 3);
    assert!(counts.starts_refused >= 1);
    let (heard, _) = timed(&mut recogniser, 1_000);
    assert_eq!(heard, Err(HearFailure::Unavailable));
}

#[test]
fn a_slow_start_is_waited_for_within_the_budget_only() {
    let supervision = Supervision {
        start_budget: Duration::from_millis(400),
        ..quick()
    };
    let mut recogniser = fake_with(&["slow-start"], supervision);
    let (first, took) = timed(&mut recogniser, 200);
    assert_eq!(first, Err(HearFailure::TimedOut));
    assert!(took <= 200 + DEADLINE_SLACK_MS);
    let (second, took) = timed(&mut recogniser, 2_000);
    assert_eq!(second, Err(HearFailure::Unavailable));
    assert!(took <= 2_000 + DEADLINE_SLACK_MS);
    assert!(recogniser.counts().hangs >= 1);
}

#[cfg(target_os = "linux")]
#[test]
fn dropping_the_recogniser_ends_its_worker() {
    let mut recogniser = fake("echo");
    recogniser.wait_ready(Duration::from_secs(5)).unwrap();
    let id = recogniser.worker_id().unwrap();
    let proc_path = format!("/proc/{id}");
    assert!(std::path::Path::new(&proc_path).exists());
    drop(recogniser);
    assert!(
        !std::path::Path::new(&proc_path).exists(),
        "the worker is gone, not a zombie"
    );
}

#[test]
fn a_missing_program_is_unavailable() {
    let command = WorkerCommand::new("/nowhere/shruti-native-worker", &[]);
    let mut recogniser = NativeRecogniser::start(command, quick());
    let (heard, _) = timed(&mut recogniser, 500);
    assert_eq!(heard, Err(HearFailure::Unavailable));
}

// covers: REQ-NATIVE-001
#[test]
fn a_clip_too_long_for_the_protocol_is_refused_at_once() {
    let mut recogniser = fake("echo");
    recogniser.wait_ready(Duration::from_secs(5)).unwrap();
    let id = recogniser.worker_id();
    let huge = vec![1_i16; 17 * 1024 * 1024];
    let started = Instant::now();
    let heard = recogniser.hear(&{
        let mut changed = request(10_000);
        changed.sound = &huge;
        changed
    });
    assert_eq!(heard.map(|_| ()), Err(HearFailure::Refused));
    // Refused before the 10 s budget runs out; half of it leaves room for a loaded machine.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "not the whole budget"
    );
    assert_eq!(recogniser.worker_id(), id, "the worker stays");
    let (heard, _) = timed(&mut recogniser, 2_000);
    assert_eq!(heard.unwrap(), "heard 16000 samples");
}

// covers: REQ-NATIVE-002
#[test]
fn speech_found_past_the_end_of_the_clip_is_a_broken_answer() {
    let mut recogniser = fake("wide-span");
    recogniser.wait_ready(Duration::from_secs(5)).unwrap();
    let found = recogniser.detect(&SECOND, SampleRate(16_000), DurationMs(2_000));
    assert_eq!(found, Err(HearFailure::Broken));
    let mut echo = fake("echo");
    let found = echo.detect(&SECOND, SampleRate(16_000), DurationMs(2_000));
    assert_eq!(found.unwrap().len(), 1);
}

// covers: REQ-NATIVE-003
#[test]
fn slow_parts_do_not_use_up_the_restart_budget() {
    let supervision = Supervision {
        starts_max: 2,
        ..quick()
    };
    let mut recogniser = fake_with(&["hang"], supervision);
    for _ in 0..4 {
        recogniser.wait_ready(Duration::from_secs(5)).unwrap();
        let (heard, took) = timed(&mut recogniser, 200);
        assert_eq!(heard, Err(HearFailure::TimedOut));
        assert!(took <= 200 + DEADLINE_SLACK_MS);
    }
    let counts = recogniser.counts();
    assert_eq!((counts.timeouts, counts.starts_refused), (4, 0));
    assert_eq!(counts.starts, 5);
}

// covers: REQ-NATIVE-003
#[test]
fn crashes_still_use_up_the_restart_budget() {
    let supervision = Supervision {
        starts_max: 2,
        ..quick()
    };
    let mut recogniser = fake_with(&["crash"], supervision);
    for _ in 0..3 {
        let _failed = timed(&mut recogniser, 1_000);
    }
    let counts = recogniser.counts();
    assert_eq!(counts.starts, 2);
    assert!(counts.starts_refused >= 1);
}
