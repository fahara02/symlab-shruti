//! Word times and spoken commands. A word placed in a field can be traced to the sound it came
//! from; a person can say "scratch that" instead of reaching for the screen. This file attacks
//! both: times that do not fit, commands in other languages, a command with nothing before it,
//! and the person's own item before a command.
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
#![allow(clippy::wildcard_enum_match_arm)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::setup::*;

const SECOND: usize = 16_000;

fn dictation() -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        draft.languages[0].commands = vec![("scratch that".to_owned(), VoiceCommand::UndoLast)];
    })
    .0
}

/// Says part `part` and answers its hearing with `answer`; returns the result step.
fn say(dictation: &mut Dictation, part: u32, answer: WishAnswer) -> Step {
    let start = u64::from(part) * 100_000;
    let steps = speak(dictation, u64::from(part) * 10, part, start, SECOND);
    let wish = hear_wishes(&steps)[0].id;
    dictation.step(
        TimeMs(u64::from(part) * 10 + 5),
        &Command::Result { wish, answer },
    )
}

fn timed(text: &str, times: &[(u32, u32)]) -> WishAnswer {
    let times = times
        .iter()
        .map(|(start_ms, end_ms)| WordTime {
            start_ms: *start_ms,
            end_ms: *end_ms,
        })
        .collect();
    WishAnswer::HeardTimed {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        times,
        provisional: false,
    }
}

fn plain(text: &str) -> WishAnswer {
    WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        provisional: false,
    }
}

fn refused(step: &Step) -> Option<AnswerFault> {
    step.failures.iter().find_map(|failure| match failure {
        Failure::AnswerRefused { why, .. } => Some(*why),
        _ => None,
    })
}

// covers: REQ-TRACE-001
#[test]
fn word_times_trace_every_word_to_its_sound() {
    let mut dictation = dictation();
    let step = say(
        &mut dictation,
        0,
        timed("the left door", &[(0, 200), (250, 500), (500, 900)]),
    );
    let phrase = phrases(&dictation).into_iter().next().unwrap();
    assert_eq!(refused(&step), None);
    assert_eq!(phrase.times.len(), 3);
    assert_eq!(
        phrase.times[1],
        Stretch {
            from: SampleOffset(4_000),
            to: SampleOffset(8_000)
        }
    );
    let span = Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start: 1, end: 3 },
    };
    let sound = dictation.board().sound_of(&[span]).unwrap();
    assert_eq!(
        (sound.from, sound.to),
        (SampleOffset(4_000), SampleOffset(14_400))
    );
}

// covers: REQ-TRACE-001
#[test]
fn times_that_do_not_fit_are_refused_and_the_next_recogniser_is_asked() {
    for (times, what) in [
        (vec![(0, 200), (250, 500)], "one time missing"),
        (
            vec![(0, 200), (300, 250), (400, 500)],
            "a word ends before it begins",
        ),
        (
            vec![(500, 600), (100, 200), (700, 800)],
            "times run backwards",
        ),
        (
            vec![(0, 200), (250, 500), (600, 1_200)],
            "a word after the part ends",
        ),
    ] {
        let mut dictation = dictation();
        let step = say(&mut dictation, 0, timed("the left door", &times));
        assert_eq!(refused(&step), Some(AnswerFault::BadTimes), "{what}");
        assert!(
            hear_wishes(&[step]).len() == 1,
            "{what}: the next recogniser is asked"
        );
    }
}

// covers: REQ-TRACE-001
#[test]
fn words_without_times_have_no_sound() {
    let mut dictation = dictation();
    say(&mut dictation, 0, plain("the left door"));
    let span = Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start: 0, end: 1 },
    };
    assert_eq!(dictation.board().sound_of(&[span]), None);
}

// covers: REQ-VOICE-001
#[test]
fn scratch_that_takes_out_the_phrase_before_and_itself() {
    let mut dictation = dictation();
    say(&mut dictation, 0, plain("the left door"));
    say(&mut dictation, 1, plain("the right window"));
    let step = say(&mut dictation, 2, plain("Scratch that."));
    let kinds: Vec<u8> = step.events.iter().map(|event| event.kind.tag()).collect();
    assert!(kinds.contains(&19), "the command is an event: {kinds:?}");
    assert_eq!(
        dictation.durable().phrases,
        vec![PartNo(0)],
        "only the first phrase stands"
    );
    let tally = dictation.tally().unwrap();
    assert_eq!(
        tally.withdrawn, 5,
        "the window phrase and the command are withdrawn"
    );
}

// covers: REQ-VOICE-001
#[test]
fn a_command_with_nothing_before_it_takes_out_only_itself() {
    let mut dictation = dictation();
    say(&mut dictation, 0, plain("scratch that"));
    assert!(dictation.durable().phrases.is_empty());
    assert_eq!(dictation.tally().unwrap().withdrawn, 2);
}

// covers: REQ-VOICE-001
#[test]
fn a_command_inside_a_longer_phrase_is_just_words() {
    let mut dictation = dictation();
    say(&mut dictation, 0, plain("please scratch that mark"));
    assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
}

// covers: REQ-VOICE-001
#[test]
fn a_language_without_commands_writes_the_words() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    say(&mut dictation, 0, plain("scratch that"));
    assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
}

// Deliberate break: in crates/shruti-core/src/dictation/commit.rs, never treat a phrase as a
// command (`if let Some(command) = …` -> `if let Some(command) = None::<VoiceCommand>`):
// `scratch_that_takes_out_the_phrase_before_and_itself` fails.
