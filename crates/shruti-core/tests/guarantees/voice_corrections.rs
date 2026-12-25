//! Spoken corrections and moves of the cursor: "no, <word>", "change <a> to <b>", "next row" and
//! "go to <name>". A correction may only put heard words in the place of heard words (no word of
//! its own), must never touch the person's words or a word a question waits on, must leave every
//! word accounted for, and must not act on words two hearings heard differently. This file
//! attacks each of these, and a phrase that only looks like a command.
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

const SECOND: usize = 16_000;

fn pattern(command: VoiceCommand, prefix: &str, middle: &str) -> CommandPattern {
    CommandPattern {
        command,
        prefix: prefix.to_owned(),
        middle: middle.to_owned(),
    }
}

/// English with the command phrases and patterns, and spoken names of two fields.
fn with_commands(draft: &mut SettingsDraft) {
    draft.live_words = false;
    let english = &mut draft.languages[0];
    english.commands = vec![
        ("scratch that".to_owned(), VoiceCommand::UndoLast),
        ("next row".to_owned(), VoiceCommand::NextRow),
    ];
    english.patterns = vec![
        pattern(VoiceCommand::CorrectLast, "no", ""),
        pattern(VoiceCommand::Change, "change", "to"),
        pattern(VoiceCommand::GoTo, "go to", ""),
    ];
    draft.layout.fields[1].names = vec![("en".to_owned(), "the summary".to_owned())];
    draft.layout.fields[2].fields[1].names = vec![("en".to_owned(), "amount".to_owned())];
}

fn dictation() -> Dictation {
    start_with(with_commands).0
}

/// Says part `part` and answers its first hearing with `text`; returns the result step.
fn say(dictation: &mut Dictation, part: u32, text: &str) -> Step {
    let steps = speak(
        dictation,
        u64::from(part) * 10,
        part,
        u64::from(part) * 100_000,
        SECOND,
    );
    let wish = hear_wishes(&steps)[0].id;
    heard(dictation, u64::from(part) * 10 + 5, wish, text)
}

/// Answers the placement wishes of a step with "everything in notes".
fn place(dictation: &mut Dictation, step: &Step) -> Step {
    let wish = place_wishes(std::slice::from_ref(step))[0].id;
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    dictation.step(TimeMs(9_000), &Command::Result { wish, answer })
}

/// The dictation's live words in spoken order, answers and corrections in their place.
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

fn span(source: Source, start: u32, end: u32) -> Span {
    Span {
        source,
        words: WordRange { start, end },
    }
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

// covers: REQ-VOICE-002, REQ-VOICE-005
#[test]
fn no_word_replaces_the_one_decisive_word_of_the_phrase_before() {
    let mut dictation = dictation();
    say(&mut dictation, 0, "the left door is open");
    let step = say(&mut dictation, 1, "No, right.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::CorrectLast]);
    let target = span(Source::Part(PartNo(0)), 1, 2);
    let with = span(Source::Part(PartNo(1)), 1, 2);
    assert_eq!(
        corrections(&step),
        vec![(target, with)],
        "the decisive word, 'left', is replaced by the heard word"
    );
    assert_eq!(reading(&dictation), "the right. door is open");
    let tally = dictation.tally().unwrap();
    assert_eq!(tally.replaced, 1, "the old word is marked replaced");
    assert_eq!(tally.withdrawn, 2, "the command's own words are withdrawn");
    assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
    still_whole(&dictation);
}

// covers: REQ-VOICE-002, REQ-FIX-004
#[test]
fn no_word_after_two_decisive_words_is_not_a_guess() {
    let mut dictation = dictation();
    say(&mut dictation, 0, "the left door is not open");
    let step = say(&mut dictation, 1, "No, right.");
    assert!(spoken_commands(&step).is_empty(), "0.1.0 replaced 'not'");
    assert!(corrections(&step).is_empty());
    assert_eq!(reading(&dictation), "the left door is not open No, right.");
    still_whole(&dictation);
}

// covers: REQ-VOICE-002
#[test]
fn a_corrected_word_can_be_corrected_again() {
    let mut dictation = dictation();
    say(&mut dictation, 0, "rust on the left side");
    say(&mut dictation, 1, "no right");
    let step = say(&mut dictation, 2, "no left");
    let (target, _) = corrections(&step)[0];
    assert!(
        matches!(target.source, Source::Amendment(_)),
        "the second correction replaces the first one's word"
    );
    assert_eq!(reading(&dictation), "rust on the left side");
    still_whole(&dictation);
}

// covers: REQ-VOICE-002, REQ-ACC-001
#[test]
fn an_item_holding_the_corrected_word_goes_and_its_other_words_are_placed_again() {
    let mut dictation = dictation();
    let step = say(&mut dictation, 0, "the left door");
    place(&mut dictation, &step);
    assert_eq!(dictation.board().items.len(), 1);
    let step = say(&mut dictation, 1, "no right");
    let removed = step.events.iter().any(|event| match &event.kind {
        EventKind::Placed(placement) => placement
            .changes
            .iter()
            .any(|change| matches!(change, Change::Removed(_))),
        _ => false,
    });
    assert!(
        removed,
        "the engine's item with the replaced word is taken away"
    );
    assert!(dictation.board().items.is_empty());
    assert_eq!(
        dictation.tally().unwrap().not_placed,
        3,
        "its words wait to be placed"
    );
    place(&mut dictation, &step);
    let texts: Vec<&str> = dictation
        .board()
        .items
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(
        texts,
        vec!["the door", "right"],
        "only heard words are placed"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-002, REQ-USER-001
#[test]
fn the_persons_word_is_never_corrected() {
    let mut dictation = dictation();
    let step = say(&mut dictation, 0, "the left door");
    place(&mut dictation, &step);
    let item = dictation.board().items.iter().next().unwrap().clone();
    dictation.step(
        TimeMs(9_100),
        &Command::Edited {
            items: vec![item.id],
        },
    );
    let step = say(&mut dictation, 1, "no right");
    assert!(
        spoken_commands(&step).is_empty(),
        "the person's word is theirs"
    );
    assert_eq!(dictation.durable().phrases, vec![PartNo(0), PartNo(1)]);
    assert_eq!(
        dictation.board().items.get(item.id).unwrap().text,
        item.text
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-005
#[test]
fn a_phrase_that_only_looks_like_a_correction_is_words() {
    for (before, said, why) in [
        (
            Some("the left door"),
            "no water",
            "the word is not decisive",
        ),
        (Some("the left door"), "no left side", "more than one word"),
        (None, "no left", "nothing before to correct"),
        (Some("a wooden door"), "no left", "no decisive word before"),
        (
            Some("the left door"),
            "please no left",
            "the pattern is not the whole phrase",
        ),
        (Some("the left door"), "no", "the pattern without its word"),
    ] {
        let mut dictation = dictation();
        let mut part = 0;
        if let Some(before) = before {
            say(&mut dictation, 0, before);
            part = 1;
        }
        let step = say(&mut dictation, part, said);
        assert!(spoken_commands(&step).is_empty(), "{why}");
        assert!(dictation.durable().phrases.contains(&PartNo(part)), "{why}");
        still_whole(&dictation);
    }
}

// covers: REQ-VOICE-005, REQ-DOUBT-002
#[test]
fn a_correction_heard_differently_is_not_obeyed_and_asks() {
    let (mut dictation, _) = start_with(|draft| {
        with_commands(draft);
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "the left door");
    heard(&mut dictation, 2, wishes[1].id, "the left door");
    let steps = speak(&mut dictation, 10, 1, 100_000, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 11, wishes[0].id, "no right");
    let step = heard(&mut dictation, 12, wishes[1].id, "no left");
    assert!(
        spoken_commands(&step).is_empty(),
        "a disputed correction does nothing"
    );
    assert_eq!(dictation.board().questions.len(), 1, "the person is asked");
    assert_eq!(reading(&dictation), "the left door no right");
    still_whole(&dictation);
}

// covers: REQ-VOICE-003, REQ-VOICE-005
#[test]
fn change_replaces_the_heard_words_in_the_newest_phrase_holding_them() {
    let mut dictation = dictation();
    say(&mut dictation, 0, "the old door and the left window");
    say(&mut dictation, 1, "a small dust");
    let step = say(&mut dictation, 2, "change the left to the right");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::Change]);
    let target = span(Source::Part(PartNo(0)), 4, 6);
    let with = span(Source::Part(PartNo(2)), 4, 6);
    assert_eq!(corrections(&step), vec![(target, with)]);
    assert_eq!(
        reading(&dictation),
        "the old door and the right window a small dust"
    );
    assert_eq!(dictation.tally().unwrap().withdrawn, 6);
    still_whole(&dictation);

    let mut twice = self::dictation();
    say(&mut twice, 0, "the left door and the left window");
    let step = say(&mut twice, 1, "change the left to the right");
    assert!(
        spoken_commands(&step).is_empty(),
        "words said twice are not a guess (0.1.0 took the last)"
    );
    still_whole(&twice);
}

// covers: REQ-VOICE-003
#[test]
fn change_finds_equivalent_forms_and_reaches_only_recent_phrases() {
    let (mut dictation, _) = start_with(|draft| {
        with_commands(draft);
        draft.languages[0].equivalents = vec![vec!["18".to_owned(), "eighteen".to_owned()]];
    });
    say(&mut dictation, 0, "size 18 mm");
    let step = say(&mut dictation, 1, "change eighteen to nineteen");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::Change]);
    assert_eq!(reading(&dictation), "size nineteen mm");

    let mut dictation = dictation_with_old_phrase();
    let reach = defaults::CORRECTION_REACH_PHRASES.default as u32;
    let step = say(&mut dictation, reach + 1, "change water to dust");
    assert!(
        spoken_commands(&step).is_empty(),
        "words older than the reach are not changed; the phrase stays words"
    );
    still_whole(&dictation);
}

/// "a water" said first, then as many other phrases as the reach of a change.
fn dictation_with_old_phrase() -> Dictation {
    let mut dictation = dictation();
    say(&mut dictation, 0, "a water");
    for part in 1..=defaults::CORRECTION_REACH_PHRASES.default as u32 {
        say(&mut dictation, part, "a door");
    }
    dictation
}

// covers: REQ-VOICE-004
#[test]
fn next_row_moves_the_cursor_down_one_row_of_its_group() {
    let mut dictation = dictation();
    let focus = Focus {
        field: Some(FieldId("amount".to_owned())),
        row: 1,
        only: false,
    };
    dictation.step(TimeMs(1), &Command::Focus(focus.clone()));
    let step = say(&mut dictation, 0, "Next row.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::NextRow]);
    assert_eq!(dictation.durable().focus, Focus { row: 2, ..focus });
    assert_eq!(dictation.tally().unwrap().withdrawn, 2);

    let mut plain = dictation_with_focus("notes", 0);
    let step = say(&mut plain, 0, "next row");
    assert!(
        spoken_commands(&step).is_empty(),
        "a plain field has no rows: words"
    );
    still_whole(&plain);
}

fn dictation_with_focus(field: &str, row: u32) -> Dictation {
    let mut dictation = dictation();
    let focus = Focus {
        field: Some(FieldId(field.to_owned())),
        row,
        only: false,
    };
    dictation.step(TimeMs(1), &Command::Focus(focus));
    dictation
}

// covers: REQ-VOICE-004, REQ-VOICE-005
#[test]
fn go_to_moves_the_cursor_to_the_field_of_that_spoken_name() {
    let mut dictation = dictation();
    let step = say(&mut dictation, 0, "Go to the summary.");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::GoTo]);
    let summary = Some(FieldId("summary".to_owned()));
    assert_eq!(dictation.durable().focus.field, summary);
    let step = say(&mut dictation, 1, "go to amount");
    assert_eq!(spoken_commands(&step), vec![VoiceCommand::GoTo]);
    let focus = &dictation.durable().focus;
    assert_eq!(
        (focus.field.clone(), focus.row),
        (Some(FieldId("amount".to_owned())), 1)
    );
    let step = say(&mut dictation, 2, "go to the kitchen");
    assert!(
        spoken_commands(&step).is_empty(),
        "no field of that name: words"
    );
    still_whole(&dictation);
}

// covers: REQ-VOICE-005, REQ-THROW-002
#[test]
fn command_settings_that_cannot_work_are_refused_at_once() {
    let problems = |change: fn(&mut SettingsDraft)| {
        let mut draft = draft();
        change(&mut draft);
        Settings::check(&draft).err().unwrap_or_default()
    };
    let inconsistent = |found: &[SettingsProblem]| {
        found
            .iter()
            .any(|problem| matches!(problem, SettingsProblem::Inconsistent { .. }))
    };
    assert!(inconsistent(&problems(|draft| {
        draft.languages[0].commands = vec![("no".to_owned(), VoiceCommand::CorrectLast)];
    })));
    assert!(inconsistent(&problems(|draft| {
        draft.languages[0].patterns = vec![pattern(VoiceCommand::Change, "change", "")];
    })));
    assert!(inconsistent(&problems(|draft| {
        draft.languages[0].patterns = vec![pattern(VoiceCommand::GoTo, " , ", "")];
    })));
    assert!(inconsistent(&problems(|draft| {
        draft.languages[0].patterns = vec![pattern(VoiceCommand::NextRow, "next", "")];
    })));
    let unknown = problems(|draft| {
        draft.layout.fields[0].names = vec![("fr".to_owned(), "notes".to_owned())];
    });
    assert!(matches!(unknown[..], [SettingsProblem::Unknown { .. }]));
    let group = problems(|draft| {
        draft.layout.fields[2].names = vec![("en".to_owned(), "rows".to_owned())];
    });
    assert!(matches!(group[..], [SettingsProblem::BadName { .. }]));
    let twice = problems(|draft| {
        draft.layout.fields[0].names = vec![("en".to_owned(), "Notes".to_owned())];
        draft.layout.fields[1].names = vec![("en".to_owned(), "notes".to_owned())];
    });
    assert!(matches!(twice[..], [SettingsProblem::Duplicate { .. }]));
}

// covers: REQ-VOICE-002, REQ-SAME-003, REQ-SAME-005
#[test]
fn corrections_rebuild_after_a_crash_and_count_once() {
    let mut dictation = dictation();
    say(&mut dictation, 0, "the left door");
    say(&mut dictation, 1, "no right");
    let events = dictation.events().to_vec();
    let (rebuilt, _) = Dictation::rebuild(events, TimeMs(100)).unwrap();
    assert_eq!(reading(&rebuilt), "the right door");
    assert_eq!(rebuilt.tally().unwrap(), dictation.tally().unwrap());
    still_whole(&rebuilt);
}

// Deliberate break: in crates/shruti-core/src/dictation/voice.rs, `obey` without its last line
// (`self.undo_phrase(part);`): the command's words stay live, and
// `no_word_replaces_the_last_decisive_word_of_the_phrase_before` fails (withdrawn 0, not 2).
