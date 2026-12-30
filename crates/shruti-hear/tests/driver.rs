//! The driver does a dictation's wishes with injected recognisers, live reader, placer and clock.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use shruti_core::*;
use shruti_hear::fakes::{Scripted, ScriptedPlace, ScriptedRecogniser};
use shruti_hear::{Clock, Driver, FakeClock, HearFailure, Place, Recognise, World};

const RATE: u64 = 16_000;

fn settings(names: &[&str], live_words: bool) -> Settings {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: names
            .iter()
            .map(|name| RecogniserDraft::new(name))
            .collect(),
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).unwrap()
}

fn world(clock: &FakeClock, recognisers: Vec<(&str, ScriptedRecogniser)>) -> World {
    let mut by_name: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
    for (name, recogniser) in recognisers {
        by_name.insert(name.to_owned(), Box::new(recogniser));
    }
    World::new(by_name, Box::new(clock.clone()))
}

fn notes(words: u32) -> Proposal {
    Proposal {
        items: vec![ProposedItem {
            keep: None,
            place: shruti_core::Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            },
            certainty: Certainty::Certain,
            spans: vec![Span {
                source: Source::Part(PartNo(0)),
                words: WordRange {
                    start: 0,
                    end: words,
                },
            }],
        }],
        ..Proposal::default()
    }
}

fn say(driver: &mut Driver, part: u32, samples: u64) -> Vec<Step> {
    say_with(driver, part, samples, true)
}

/// Sends a whole part, then its cut saying whether the client heard a voice in it.
fn say_with(driver: &mut Driver, part: u32, samples: u64, voiced: bool) -> Vec<Step> {
    let part_start = SampleOffset(u64::from(part) * samples);
    let frame = Frame {
        part: PartNo(part),
        part_start,
        offset: Samples(0),
        pcm: vec![1; usize::try_from(samples).unwrap()],
    };
    let mut steps = driver.command(&Command::Sound(frame));
    steps.extend(driver.command(&Command::Cut {
        part: PartNo(part),
        part_start,
        length: Samples(samples),
        voiced,
    }));
    steps
}

fn board_text(driver: &Driver) -> Vec<String> {
    let board = driver.dictation().board();
    board
        .items
        .iter()
        .map(|item| item.text.as_str().to_owned())
        .collect()
}

#[test]
fn a_part_is_heard_by_the_named_recogniser_and_placed() {
    let clock = FakeClock::at(TimeMs(0));
    let local = ScriptedRecogniser::new(vec![Scripted::text("no water seen")]).on(&clock);
    let calls = local.calls();
    let mut parts = world(&clock, vec![("local", local)]);
    let place: Box<dyn Place + Send> = Box::new(ScriptedPlace::new(vec![Ok(notes(3))]));
    parts.place = Some(place);
    let (mut driver, _) = Driver::start(settings(&["local"], false), parts);
    clock.advance(DurationMs(1_000));
    say(&mut driver, 0, RATE);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(board_text(&driver), vec!["no water seen".to_owned()]);
    assert_eq!(driver.waiting(), 0);
}

#[test]
fn a_failing_recogniser_hands_the_part_to_the_next() {
    let clock = FakeClock::at(TimeMs(0));
    let first = ScriptedRecogniser::new(vec![Scripted::failure(HearFailure::Crashed)]);
    let second = ScriptedRecogniser::new(vec![Scripted::text("left side")]);
    let (first_calls, second_calls) = (first.calls(), second.calls());
    let parts = world(&clock, vec![("first", first), ("second", second)]);
    let (mut driver, _) = Driver::start(settings(&["first", "second"], false), parts);
    say(&mut driver, 0, RATE);
    assert_eq!(first_calls.load(Ordering::SeqCst), 1);
    assert_eq!(second_calls.load(Ordering::SeqCst), 1);
    assert!(driver.dictation().board().sources.iter().next().is_some());
}

#[test]
fn a_slow_recogniser_is_cut_at_its_budget_and_the_next_one_hears() {
    let clock = FakeClock::at(TimeMs(0));
    let slow_answer = Scripted::text("late words").taking(DurationMs(60_000));
    let slow = ScriptedRecogniser::new(vec![slow_answer]).on(&clock);
    let quick = ScriptedRecogniser::new(vec![Scripted::text("in time")]).on(&clock);
    let quick_calls = quick.calls();
    let parts = world(&clock, vec![("slow", slow), ("quick", quick)]);
    let (mut driver, _) = Driver::start(settings(&["slow", "quick"], false), parts);
    say(&mut driver, 0, RATE);
    let budget = defaults::ANSWER_BUDGET_MS.default;
    assert!(
        clock.now().0 <= budget,
        "the clock moved by the slow one's budget only"
    );
    assert_eq!(quick_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_recogniser_missing_from_the_world_is_unavailable() {
    let clock = FakeClock::at(TimeMs(0));
    let there = ScriptedRecogniser::new(vec![Scripted::text("words")]);
    let calls = there.calls();
    let parts = world(&clock, vec![("there", there)]);
    let (mut driver, _) = Driver::start(settings(&["absent", "there"], false), parts);
    say(&mut driver, 0, RATE);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn live_words_are_read_by_the_live_recogniser() {
    let clock = FakeClock::at(TimeMs(0));
    let mut parts = world(&clock, Vec::new());
    let live: Box<dyn Recognise + Send> =
        Box::new(ScriptedRecogniser::new(vec![Scripted::text("so far")]));
    parts.live = Some(live);
    let (mut driver, _) = Driver::start(settings(&["local"], true), parts);
    let frame = Frame {
        part: PartNo(0),
        part_start: SampleOffset(0),
        offset: Samples(0),
        pcm: vec![1; 2 * 16_000],
    };
    let steps = driver.command(&Command::Sound(frame));
    let live: Vec<&LiveWords> = steps.iter().flat_map(|step| &step.live).collect();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].part, PartNo(0));
}

#[test]
fn a_tick_is_sent_only_when_the_deadline_has_come() {
    let clock = FakeClock::at(TimeMs(0));
    let parts = world(&clock, Vec::new());
    let (mut driver, _) = Driver::start(settings(&["absent"], false), parts);
    // Part 1 without part 0: the dictation waits for part 0 until its deadline.
    say(&mut driver, 1, RATE);
    let deadline = driver.next_deadline().expect("a wait for the missing part");
    assert!(driver.tick().is_empty());
    clock.set(deadline);
    let steps = driver.tick();
    assert_eq!(steps.len(), 1);
    assert!(!steps[0].events.is_empty());
}

#[test]
fn the_same_script_gives_the_same_events() {
    let run = || {
        let clock = FakeClock::at(TimeMs(0));
        let first = ScriptedRecogniser::new(vec![
            Scripted::failure(HearFailure::TimedOut),
            Scripted::text("two"),
        ])
        .on(&clock);
        let second = ScriptedRecogniser::new(vec![Scripted::text("one")]).on(&clock);
        let parts = world(&clock, vec![("first", first), ("second", second)]);
        let (mut driver, _) = Driver::start(settings(&["first", "second"], false), parts);
        say(&mut driver, 0, RATE);
        clock.advance(DurationMs(250));
        say(&mut driver, 1, RATE);
        driver.dictation().encoded()
    };
    assert_eq!(run(), run());
}

/// A placer that notes the time it was given.
struct Timed {
    left: std::sync::Arc<std::sync::Mutex<Vec<DurationMs>>>,
}

impl Place for Timed {
    fn propose(
        &mut self,
        _dictation: &Dictation,
        _wish: &PlaceWish,
        left: DurationMs,
    ) -> Result<Proposal, WishFailed> {
        self.left.lock().unwrap().push(left);
        Ok(notes(3))
    }
}

// covers: REQ-HEAR-001
#[test]
fn a_placer_is_given_the_time_left_for_its_wish() {
    let clock = FakeClock::at(TimeMs(0));
    let local = ScriptedRecogniser::new(vec![Scripted::text("no water seen")]).on(&clock);
    let mut parts = world(&clock, vec![("local", local)]);
    let left = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    parts.place = Some(Box::new(Timed {
        left: std::sync::Arc::clone(&left),
    }));
    let (mut driver, _) = Driver::start(settings(&["local"], false), parts);
    say(&mut driver, 0, RATE);
    let given = left.lock().unwrap().clone();
    assert!(!given.is_empty(), "the placer was asked");
    assert!(given.iter().all(|left| left.0 > 0), "{given:?}");
}

/// A recogniser that keeps the size of the word list and `voiced` of every request, and hears
/// nothing.
#[derive(Clone, Default)]
struct Watching(std::sync::Arc<std::sync::Mutex<Vec<(usize, bool)>>>);

impl Recognise for Watching {
    fn hear(
        &mut self,
        request: &shruti_hear::Request<'_>,
    ) -> Result<shruti_hear::Heard, HearFailure> {
        self.0
            .lock()
            .unwrap()
            .push((request.words.len(), request.voiced));
        Ok(shruti_hear::Heard {
            text: Spoken::new(String::new()),
            confidence: None,
        })
    }
}

// covers: REQ-HEAR-003
#[test]
fn a_part_without_a_voice_is_asked_with_no_word_list_or_not_at_all() {
    let cases = [
        (shruti_hear::HearUnvoiced::Ask, vec![(1, true), (0, false)]),
        (shruti_hear::HearUnvoiced::Skip, vec![(1, true)]),
    ];
    for (hear_unvoiced, expected) in cases {
        let clock = FakeClock::at(TimeMs(0));
        let watching = Watching::default();
        let mut by_name: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        by_name.insert("local".to_owned(), Box::new(watching.clone()));
        let mut parts = World::new(by_name, Box::new(clock.clone()));
        parts.hear_unvoiced = hear_unvoiced;
        let mut english = LanguageDraft::new("en", &[Script::Latin]);
        english.words = vec!["listed".to_owned()];
        let draft = SettingsDraft {
            language: "en".to_owned(),
            languages: vec![english],
            recognisers: vec![RecogniserDraft::new("local")],
            live_words: false,
            placement: false,
            ..SettingsDraft::default()
        };
        let (mut driver, _) = Driver::start(Settings::check(&draft).unwrap(), parts);
        say_with(&mut driver, 0, RATE, true);
        say_with(&mut driver, 1, RATE, false);
        assert_eq!(*watching.0.lock().unwrap(), expected, "{hear_unvoiced:?}");
        let reasons: Vec<NotHeardReason> = driver
            .dictation()
            .events()
            .iter()
            .filter_map(|event| {
                if let EventKind::NotHeard(ended) = &event.kind {
                    Some(ended.reason)
                } else {
                    None
                }
            })
            .collect();
        let silence = vec![NotHeardReason::EmptyAnswer, NotHeardReason::Unvoiced];
        assert_eq!(reasons, silence, "silence either way: {hear_unvoiced:?}");
    }
}
