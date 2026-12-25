//! A command at the end of a phrase ("Twelve millimetres. Scratch that." heard as one phrase)
//! acts only when the language switches it on, and only where it is a sentence of its own or
//! stands after a pause in the word times; anywhere else it stays words. And corrections never
//! eat findings: "No crack." is a finding, not a correction. This file attacks both, in English
//! and in Bangla, and checks that every word stays accounted for and the events rebuild it.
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
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    clippy::cognitive_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::setup::*;

/// Three seconds: room for word times with pauses in them.
const LENGTH: usize = 48_000;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// English and Bangla with "scratch that", "next row" and "no, <word>"; `trailing` switches
/// commands on at the end of a phrase in both.
fn with_commands(draft: &mut SettingsDraft, trailing: &[VoiceCommand]) {
    draft.live_words = false;
    let no = |prefix: &str| CommandPattern {
        command: VoiceCommand::CorrectLast,
        prefix: prefix.to_owned(),
        middle: String::new(),
    };
    let english = &mut draft.languages[0];
    english.commands = vec![
        ("scratch that".to_owned(), VoiceCommand::UndoLast),
        ("next row".to_owned(), VoiceCommand::NextRow),
    ];
    english.patterns = vec![no("no")];
    english.trailing_commands = trailing.to_vec();
    let bangla = &mut draft.languages[1];
    bangla.decisive = words(&["না", "নেই", "আছে", "ডান", "বাম"]);
    bangla.commands = vec![("বাদ দাও".to_owned(), VoiceCommand::UndoLast)];
    bangla.patterns = vec![no("না")];
    bangla.trailing_commands = trailing.to_vec();
}

fn start_dictation(trailing: &[VoiceCommand]) -> Dictation {
    start_with(|draft| with_commands(draft, trailing)).0
}

/// Like `start_dictation`, with "scratch that" taking back the last sentence only.
fn by_sentence(trailing: &[VoiceCommand]) -> Dictation {
    start_with(|draft| {
        with_commands(draft, trailing);
        draft
            .languages
            .iter_mut()
            .for_each(|language| language.undo_last_sentence = true);
    })
    .0
}

/// Says part `part`, heard as `text` with word times in ms (none when `times` is empty).
fn say_timed(dictation: &mut Dictation, part: u32, text: &str, times: &[(u32, u32)]) -> Step {
    let at = u64::from(part) * 10;
    let steps = speak(dictation, at, part, u64::from(part) * 100_000, LENGTH);
    let wish = hear_wishes(&steps)[0].id;
    let text = Spoken::new(text.to_owned());
    let times: Vec<WordTime> = times
        .iter()
        .map(|(start_ms, end_ms)| WordTime {
            start_ms: *start_ms,
            end_ms: *end_ms,
        })
        .collect();
    let answer = WishAnswer::HeardTimed {
        text,
        confidence: None,
        times,
        provisional: false,
    };
    dictation.step(TimeMs(at + 5), &Command::Result { wish, answer })
}

fn say(dictation: &mut Dictation, part: u32, text: &str) -> Step {
    say_timed(dictation, part, text, &[])
}

/// Word times of `count` words, 200 ms each and 50 ms apart, with a longer silence of `pause`
/// ms before word `before`.
fn times(count: u32, before: u32, pause: u32) -> Vec<(u32, u32)> {
    let mut start = 0;
    (0..count)
        .map(|word| {
            start += if word == before { pause } else { 50 };
            let time = (start, start + 200);
            start += 200;
            time
        })
        .collect()
}

/// The dictation's live words in spoken order.
fn reading(dictation: &Dictation) -> String {
    let board = dictation.board();
    let words: Vec<String> = board
        .reading()
        .into_iter()
        .map(|(source, index)| {
            let text = board.sources.get(source).unwrap();
            text.words[index as usize].as_str().to_owned()
        })
        .collect();
    words.join(" ")
}

fn spoken_commands(step: &Step) -> Vec<VoiceCommand> {
    step.events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Spoken { command, .. } => Some(command),
            _ => None,
        })
        .collect()
}

fn corrections(step: &Step) -> Vec<(Span, Span)> {
    step.events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Corrected { target, with } => Some((target, with)),
            _ => None,
        })
        .collect()
}

/// Every word is in one place, and the events rebuild the same state and read back.
fn still_whole(dictation: &Dictation) {
    let tally = dictation.tally().expect("accounting holds");
    let words: u64 = dictation
        .board()
        .sources
        .iter()
        .map(|(_, text)| u64::from(text.len()))
        .sum();
    assert_eq!(tally.total(), words, "every word is accounted for");
    let rebuilt = Durable::replay(dictation.events()).expect("the events replay");
    assert_eq!(
        &rebuilt,
        dictation.durable(),
        "the events rebuild the state"
    );
    let decoded = decode_events(dictation.encoded().bytes()).expect("the journal reads back");
    assert_eq!(decoded.as_slice(), dictation.events());
}

const UNDO: &[VoiceCommand] = &[VoiceCommand::UndoLast];

// covers: REQ-VOICE-006
#[test]
fn scratch_that_as_the_last_sentence_of_a_phrase_takes_out_that_phrase() {
    let mut dictation = start_dictation(UNDO);
    say(&mut dictation, 0, "Left window cracked.");
    let step = say(&mut dictation, 1, "Twelve millimetres. Scratch that.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::UndoLast]);
    let undone = step
        .events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Undone { part, .. } if part == PartNo(1)));
    assert!(
        undone,
        "the phrase the command ends is undone, not the one before"
    );
    assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
    assert_eq!(reading(&dictation), "Left window cracked.");
    assert_eq!(dictation.tally().unwrap().withdrawn, 4);
    still_whole(&dictation);
}

// covers: REQ-VOICE-006
#[test]
fn scratch_that_takes_only_the_sentence_before_it() {
    let mut dictation = by_sentence(UNDO);
    let step = say(
        &mut dictation,
        0,
        "Left window cracked. Twelve millimetres. Scratch that.",
    );
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::UndoLast]);
    assert_eq!(
        dictation.durable().phrases,
        vec![PartNo(0)],
        "the phrase stays"
    );
    assert_eq!(reading(&dictation), "Left window cracked.");
    let tally = dictation.tally().unwrap();
    assert_eq!((tally.withdrawn, tally.not_placed), (4, 3));
    assert!(
        !place_wishes(&[step]).is_empty(),
        "the words left are placed"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-006
#[test]
fn a_command_after_a_pause_in_the_word_times_acts_and_without_one_it_is_words() {
    let said = "Left window cracked, scratch that";
    let cases = [
        ("a pause before it", times(5, 3, 400), true),
        ("a pause of exactly the setting", times(5, 3, 300), true),
        ("no pause", times(5, 3, 60), false),
        ("no word times", Vec::new(), false),
    ];
    for (label, times, acts) in cases {
        let mut dictation = start_dictation(UNDO);
        let step = say_timed(&mut dictation, 0, said, &times);
        assert_eq!(!spoken_commands(&step).is_empty(), acts, "{label}");
        assert_eq!(dictation.durable().phrases.is_empty(), acts, "{label}");
        still_whole(&dictation);
    }
    let mut dictation = by_sentence(UNDO);
    let said = "Left window cracked. Twelve millimetres scratch that";
    say_timed(&mut dictation, 0, said, &times(7, 5, 500));
    assert_eq!(
        reading(&dictation),
        "Left window cracked.",
        "back to the sentence end"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-006
#[test]
fn a_command_at_the_end_stays_words_unless_switched_on_and_at_a_boundary() {
    let cases: [(&[VoiceCommand], &str, &str); 5] = [
        (&[], "Twelve millimetres. Scratch that.", "not switched on"),
        (
            UNDO,
            "Twelve millimetres scratch that.",
            "no sentence end, no pause",
        ),
        (UNDO, "Scratch that window frame.", "not at the end"),
        (UNDO, "The scratch that was left.", "inside the phrase"),
        (
            UNDO,
            "Twelve millimetres. Scratch.",
            "only part of the command",
        ),
    ];
    for (trailing, said, why) in cases {
        let mut dictation = start_dictation(trailing);
        let step = say(&mut dictation, 0, said);
        assert!(spoken_commands(&step).is_empty(), "{why}");
        assert_eq!(reading(&dictation), said, "{why}");
        still_whole(&dictation);
    }
}

// covers: REQ-VOICE-006
#[test]
fn the_same_holds_in_bangla() {
    let mut dictation = by_sentence(UNDO);
    dictation.step(
        TimeMs(1),
        &Command::Language {
            code: "bn".to_owned(),
        },
    );
    let step = say(&mut dictation, 0, "বাম জানালা ভাঙা। বারো মিলিমিটার। বাদ দাও।");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::UndoLast]);
    assert_eq!(reading(&dictation), "বাম জানালা ভাঙা।");
    let step = say(&mut dictation, 1, "ডান জানালা বাদ দাও");
    assert!(
        spoken_commands(&step).is_empty(),
        "no sentence end, no pause"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-006, REQ-DOUBT-002
#[test]
fn a_dispute_on_the_command_keeps_it_words_and_one_in_the_scratched_sentence_is_not_asked() {
    let (mut dictation, _) = start_with(|draft| {
        with_commands(draft, UNDO);
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, LENGTH);
    let wishes = hear_wishes(&steps);
    heard(
        &mut dictation,
        1,
        wishes[0].id,
        "Twelve millimetres. Scratch that.",
    );
    let step = heard(
        &mut dictation,
        2,
        wishes[1].id,
        "Twelve millimetres. Scratch left.",
    );
    assert!(
        spoken_commands(&step).is_empty(),
        "the command was heard differently"
    );
    assert_eq!(dictation.board().questions.len(), 1, "the person is asked");
    still_whole(&dictation);

    let steps = speak(&mut dictation, 10, 1, 100_000, LENGTH);
    let wishes = hear_wishes(&steps);
    heard(
        &mut dictation,
        11,
        wishes[0].id,
        "Size 12 mm. Scratch that.",
    );
    let step = heard(
        &mut dictation,
        12,
        wishes[1].id,
        "Size 15 mm. Scratch that.",
    );
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::UndoLast]);
    let asked = step
        .events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Asked(_)));
    assert!(!asked, "nobody is asked about words taken out");
    assert_eq!(
        dictation.board().questions.len(),
        1,
        "only the first question is open"
    );
    assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
    still_whole(&dictation);
}

// covers: REQ-VOICE-006, REQ-VOICE-005
#[test]
fn only_fixed_commands_that_leave_the_cursor_may_act_at_the_end() {
    assert!(
        LanguageDraft::new("en", &[Script::Latin])
            .trailing_commands
            .is_empty()
    );
    for command in [
        VoiceCommand::NextRow,
        VoiceCommand::GoTo,
        VoiceCommand::CorrectLast,
        VoiceCommand::Change,
    ] {
        let mut draft = draft();
        with_commands(&mut draft, &[command]);
        let problems = Settings::check(&draft).unwrap_err();
        let inconsistent = problems
            .iter()
            .any(|problem| matches!(problem, SettingsProblem::Inconsistent { .. }));
        assert!(inconsistent, "{command:?}: {problems:?}");
    }
    let mut draft = draft();
    with_commands(&mut draft, UNDO);
    assert!(Settings::check(&draft).is_ok());
}

// covers: REQ-VOICE-006, REQ-SAME-003
#[test]
fn commands_at_the_end_rebuild_after_a_crash() {
    let mut dictation = by_sentence(UNDO);
    say(
        &mut dictation,
        0,
        "Left window cracked. Twelve millimetres. Scratch that.",
    );
    say(&mut dictation, 1, "Door scratched.");
    let (rebuilt, _) = Dictation::rebuild(dictation.events().to_vec(), TimeMs(5_000)).unwrap();
    assert_eq!(rebuilt.board(), dictation.board());
    assert_eq!(reading(&rebuilt), "Left window cracked. Door scratched.");
    still_whole(&rebuilt);
}

// covers: REQ-VOICE-007, REQ-VOICE-002
#[test]
fn no_and_one_decisive_word_corrects_the_word_before() {
    let mut dictation = start_dictation(&[]);
    say(&mut dictation, 0, "Crack on the right side.");
    let step = say(&mut dictation, 1, "No, left.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::CorrectLast]);
    let (target, with) = corrections(&step)[0];
    let text = |span: Span| dictation.board().sources.text_of(&[span]).unwrap();
    assert_eq!(text(target), "right");
    assert_eq!(text(with), "left.");
    assert_eq!(reading(&dictation), "Crack on the left. side.");
    still_whole(&dictation);

    let mut dictation = start_dictation(&[]);
    dictation.step(
        TimeMs(1),
        &Command::Language {
            code: "bn".to_owned(),
        },
    );
    say(&mut dictation, 0, "ডান দিকে ফাটল।");
    let step = say(&mut dictation, 1, "না, বাম।");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::CorrectLast]);
    let (target, _) = corrections(&step)[0];
    assert_eq!(dictation.board().sources.text_of(&[target]).unwrap(), "ডান");
    assert_eq!(reading(&dictation), "বাম। দিকে ফাটল।");
    still_whole(&dictation);
}

// covers: REQ-VOICE-007
#[test]
fn corrections_never_eat_findings() {
    let english = [
        ("No crack.", "the word after no is not decisive"),
        ("No left window.", "more than one word after no"),
        ("No.", "nothing after no"),
    ];
    let bangla = [
        ("না ফাটল।", "the word after না is not decisive"),
        ("না বাম জানালা।", "more than one word after না"),
        ("না।", "nothing after না"),
    ];
    let cases = english
        .iter()
        .map(|(said, why)| ("en", "Crack on the right side.", *said, *why))
        .chain(
            bangla
                .iter()
                .map(|(said, why)| ("bn", "ডান দিকে ফাটল।", *said, *why)),
        );
    for (code, before, said, why) in cases {
        let mut dictation = start_dictation(&[]);
        dictation.step(
            TimeMs(1),
            &Command::Language {
                code: code.to_owned(),
            },
        );
        say(&mut dictation, 0, before);
        let step = say(&mut dictation, 1, said);
        assert!(spoken_commands(&step).is_empty(), "{code} {said}: {why}");
        assert!(corrections(&step).is_empty(), "{code} {said}: {why}");
        assert_eq!(
            dictation.durable().phrases,
            vec![PartNo(0), PartNo(1)],
            "{why}"
        );
        assert_eq!(reading(&dictation), format!("{before} {said}"), "{why}");
        still_whole(&dictation);
    }
    let mut dictation = start_dictation(&[]);
    let step = say(&mut dictation, 0, "No, left.");
    assert!(
        spoken_commands(&step).is_empty(),
        "nothing before to correct"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-008
#[test]
fn scratch_that_takes_back_the_last_sentence_only_when_switched_on() {
    let said = "The pane is cracked. The frame is loose.";
    // Said alone, after a phrase of two sentences.
    let mut on = by_sentence(&[]);
    let step = say(&mut on, 0, said);
    place_all(&mut on, &step);
    assert_eq!(on.board().items.len(), 1);
    let step = say(&mut on, 1, "Scratch that.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::UndoLast]);
    assert_eq!(reading(&on), "The pane is cracked.");
    assert_eq!(on.durable().phrases, vec![PartNo(0)], "the phrase stays");
    assert!(
        on.board().items.is_empty(),
        "the item holding the sentence goes"
    );
    assert_eq!(
        on.tally().unwrap().not_placed,
        4,
        "the other words are placed again"
    );
    still_whole(&on);
    let mut off = start_dictation(&[]);
    say(&mut off, 0, said);
    say(&mut off, 1, "Scratch that.");
    assert_eq!(reading(&off), "", "off: the whole part goes, as in 0.1.0");
    assert!(off.durable().phrases.is_empty());
    still_whole(&off);
    // Said at the end of the same phrase.
    let said = "The pane is cracked. The frame is loose. Scratch that.";
    let mut on = by_sentence(UNDO);
    say(&mut on, 0, said);
    assert_eq!(reading(&on), "The pane is cracked.");
    still_whole(&on);
    let mut off = start_dictation(UNDO);
    say(&mut off, 0, said);
    assert_eq!(reading(&off), "", "off: the whole part goes");
    assert!(off.durable().phrases.is_empty());
    still_whole(&off);
    // A phrase of one sentence goes whole either way.
    let mut on = by_sentence(&[]);
    say(&mut on, 0, "The pane is cracked.");
    say(&mut on, 1, "Scratch that.");
    assert!(on.durable().phrases.is_empty());
    still_whole(&on);
}

// covers: REQ-VOICE-008, REQ-USER-001
#[test]
fn a_last_sentence_the_person_holds_is_never_taken_back_alone() {
    let mut on = by_sentence(&[]);
    let step = say(&mut on, 0, "The pane is cracked. The frame is loose.");
    place_all(&mut on, &step);
    let item = on.board().items.iter().next().unwrap().id;
    on.step(TimeMs(9_100), &Command::Edited { items: vec![item] });
    say(&mut on, 1, "Scratch that.");
    assert!(
        on.durable().phrases.is_empty(),
        "the phrase is undone as a whole"
    );
    assert_eq!(
        on.board().items.get(item).unwrap().owner,
        Owner::Person,
        "the item stays theirs"
    );
    still_whole(&on);
}

/// Answers the placement wish of a step with "everything in notes".
fn place_all(dictation: &mut Dictation, step: &Step) {
    let wish = place_wishes(std::slice::from_ref(step))[0].id;
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    dictation.step(TimeMs(9_000), &Command::Result { wish, answer });
}
