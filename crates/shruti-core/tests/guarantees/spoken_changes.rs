//! Spoken changes that are safe for every user: "scratch that", "no, <word>" and "change <a> to
//! <b>" are carried out only when what they mean is certain. Otherwise a `NotCarriedOut` event
//! says why, the command's words stay as words and the board shows the change; a change never
//! reaches past a part that was not heard, and waits for that part's text. Each example is
//! played in English and in Bangla.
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

/// The words of one language for the examples.
#[derive(Clone, Copy)]
struct Words {
    code: &'static str,
    /// "Crack in the left window."
    left_window: &'static str,
    /// "Crack in the right window."
    right_window: &'static str,
    /// "No, right."
    no_right: &'static str,
    /// "Change left to right."
    change: &'static str,
    /// "Scratch that."
    scratch: &'static str,
    /// The word "left" as heard.
    left: &'static str,
    /// The word "right" as heard in the commands, with its stop.
    right: &'static str,
}

const ENGLISH: Words = Words {
    code: "en",
    left_window: "Crack in the left window.",
    right_window: "Crack in the right window.",
    no_right: "No, right.",
    change: "Change left to right.",
    scratch: "Scratch that.",
    left: "left",
    right: "right.",
};

const BANGLA: Words = Words {
    code: "bn",
    left_window: "বাম জানালায় ফাটল।",
    right_window: "ডান জানালায় ফাটল।",
    no_right: "না, ডান।",
    change: "বদলাও বাম কে ডান।",
    scratch: "বাতিল করো।",
    left: "বাম",
    right: "ডান।",
};

/// English and Bangla with their commands and decisive sides.
fn with_commands(draft: &mut SettingsDraft) {
    draft.live_words = false;
    let english = &mut draft.languages[0];
    english.commands = vec![("scratch that".to_owned(), VoiceCommand::UndoLast)];
    english.patterns = vec![
        pattern(VoiceCommand::CorrectLast, "no", ""),
        pattern(VoiceCommand::Change, "change", "to"),
    ];
    let bangla = &mut draft.languages[1];
    bangla.decisive = ["না", "বাম", "ডান"].map(str::to_owned).to_vec();
    bangla.commands = vec![("বাতিল করো".to_owned(), VoiceCommand::UndoLast)];
    bangla.patterns = vec![
        pattern(VoiceCommand::CorrectLast, "না", ""),
        pattern(VoiceCommand::Change, "বদলাও", "কে"),
    ];
}

fn dictation(words: Words) -> Dictation {
    let (mut dictation, _) = start_with(with_commands);
    if words.code != "en" {
        dictation.step(
            TimeMs(1),
            &Command::Language {
                code: words.code.to_owned(),
            },
        );
    }
    dictation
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

/// Says part `part` and lets every recogniser fail: the part ends not heard.
fn not_heard(dictation: &mut Dictation, part: u32) {
    let at = u64::from(part) * 10;
    let mut steps = speak(dictation, at, part, u64::from(part) * 100_000, SECOND);
    for round in 0..4 {
        if kinds(&steps)
            .iter()
            .any(|kind| matches!(kind, EventKind::NotHeard(_)))
        {
            return;
        }
        let wishes = hear_wishes(&steps);
        steps = wishes
            .iter()
            .map(|wish| {
                let answer = WishAnswer::Failed(WishFailed::Error);
                let command = Command::Result {
                    wish: wish.id,
                    answer,
                };
                dictation.step(TimeMs(at + 1 + round), &command)
            })
            .collect();
    }
    panic!("part {part} should end not heard");
}

fn late_text(dictation: &mut Dictation, part: u32, text: &str) -> Step {
    let command = Command::LateText {
        part: PartNo(part),
        text: Spoken::new(text.to_owned()),
    };
    dictation.step(TimeMs(5_000), &command)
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

fn not_carried_out(step: &Step) -> Vec<UnmadeChange> {
    step.events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::NotCarriedOut(change) => Some(change.clone()),
            _ => None,
        })
        .collect()
}

fn corrections(step: &Step) -> usize {
    step.events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Corrected { .. }))
        .count()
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

/// Parts 0, 1, 2: a phrase, a part not heard, and the command; the command's step.
fn across_a_part_not_heard(words: Words, command: &str) -> (Dictation, Step) {
    let mut dictation = dictation(words);
    say(&mut dictation, 0, words.left_window);
    not_heard(&mut dictation, 1);
    let step = say(&mut dictation, 2, command);
    (dictation, step)
}

// covers: REQ-FIX-001, REQ-FIX-002
#[test]
fn a_change_never_reaches_past_a_part_not_heard() {
    for words in [ENGLISH, BANGLA] {
        for (said, command) in [
            (words.no_right, VoiceCommand::CorrectLast),
            (words.change, VoiceCommand::Change),
            (words.scratch, VoiceCommand::UndoLast),
        ] {
            let (dictation, step) = across_a_part_not_heard(words, said);
            let unknown = NotCarriedOut::TargetUnknown {
                missing_part: PartNo(1),
            };
            let expected = UnmadeChange {
                part: PartNo(2),
                command,
                reason: unknown,
            };
            assert_eq!(not_carried_out(&step), vec![expected.clone()], "{said}");
            assert_eq!(corrections(&step), 0, "{said}: part 0 is never changed");
            assert_eq!(
                dictation.durable().phrases,
                vec![PartNo(0), PartNo(2)],
                "{said}: nothing undone, the command's words stay"
            );
            assert_eq!(
                reading(&dictation),
                format!("{} {said}", words.left_window),
                "{said}: the words stay available to be written"
            );
            assert_eq!(
                dictation.board().unmade.get(&PartNo(2)),
                Some(&expected),
                "{said}: the board shows the waiting change"
            );
            assert_eq!(dictation.readiness().not_heard, vec![PartNo(1)]);
            still_whole(&dictation);
        }
    }
}

// covers: REQ-FIX-001, REQ-FIX-002
#[test]
fn the_words_of_a_waiting_change_can_be_placed() {
    let mut dictation = dictation(ENGLISH);
    let step = say(&mut dictation, 0, ENGLISH.left_window);
    place(&mut dictation, &step);
    not_heard(&mut dictation, 1);
    let step = say(&mut dictation, 2, ENGLISH.no_right);
    assert_eq!(not_carried_out(&step).len(), 1);
    let step = place(&mut dictation, &step);
    assert!(matches!(step.answer, Answer::Taken));
    let texts: Vec<&str> = dictation
        .board()
        .items
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(texts, vec![ENGLISH.left_window, ENGLISH.no_right]);
    still_whole(&dictation);
}

// covers: REQ-FIX-003
#[test]
fn a_late_text_carries_out_the_waiting_correction_on_that_part() {
    for words in [ENGLISH, BANGLA] {
        for said in [words.no_right, words.change] {
            let (mut dictation, _) = across_a_part_not_heard(words, said);
            let step = late_text(&mut dictation, 1, words.left_window);
            assert!(matches!(step.answer, Answer::Taken), "{said}");
            assert_eq!(corrections(&step), 1, "{said}: carried out on part 1");
            let target = step
                .events
                .iter()
                .find_map(|event| match event.kind {
                    EventKind::Corrected { target, .. } => Some(target),
                    _ => None,
                })
                .unwrap();
            assert_eq!(target.source, Source::Part(PartNo(1)), "{said}");
            assert!(dictation.board().unmade.is_empty(), "{said}");
            assert_eq!(dictation.durable().phrases, vec![PartNo(0), PartNo(1)]);
            let expected = format!(
                "{} {}",
                words.left_window,
                words.left_window.replacen(words.left, words.right, 1)
            );
            assert_eq!(reading(&dictation), expected, "{said}: part 1 is changed");
            assert!(dictation.readiness().not_heard.is_empty(), "{said}");
            still_whole(&dictation);
        }
    }
}

// covers: REQ-FIX-003
#[test]
fn a_late_text_carries_out_a_waiting_scratch_on_that_part() {
    for words in [ENGLISH, BANGLA] {
        let (mut dictation, _) = across_a_part_not_heard(words, words.scratch);
        let step = late_text(&mut dictation, 1, words.right_window);
        assert!(matches!(step.answer, Answer::Taken));
        let undone: Vec<PartNo> = step
            .events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::Undone { part, .. } => Some(part),
                _ => None,
            })
            .collect();
        assert_eq!(undone, vec![PartNo(1), PartNo(2)]);
        assert_eq!(dictation.durable().phrases, vec![PartNo(0)]);
        assert_eq!(reading(&dictation), words.left_window);
        still_whole(&dictation);
    }
}

// covers: REQ-FIX-003
#[test]
fn a_late_text_that_still_leaves_the_change_uncertain_says_why() {
    let (mut dictation, _) = across_a_part_not_heard(ENGLISH, ENGLISH.no_right);
    let step = late_text(&mut dictation, 1, "a wooden door");
    assert_eq!(corrections(&step), 0);
    let changes = not_carried_out(&step);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].part, PartNo(2));
    assert_eq!(changes[0].reason.waits_for(), None, "it waits no more");
    assert!(dictation.durable().phrases.contains(&PartNo(2)));
    still_whole(&dictation);
}

// covers: REQ-FIX-003
#[test]
fn late_text_is_refused_for_a_part_that_was_heard_or_without_words() {
    let (mut dictation, _) = across_a_part_not_heard(ENGLISH, ENGLISH.no_right);
    for (part, text) in [(0, "more words"), (1, "  "), (7, "words")] {
        let step = late_text(&mut dictation, part, text);
        assert!(
            matches!(step.answer, Answer::Refused(Refused::Conflict { .. })),
            "part {part}"
        );
        assert!(step.events.is_empty());
    }
    late_text(&mut dictation, 1, ENGLISH.left_window);
    let again = late_text(&mut dictation, 1, ENGLISH.left_window);
    assert!(matches!(again.answer, Answer::Refused(_)), "once only");
    still_whole(&dictation);
}

// covers: REQ-FIX-003
#[test]
fn a_change_after_a_part_not_heard_with_a_phrase_between_acts_on_that_phrase() {
    let mut dictation = dictation(ENGLISH);
    say(&mut dictation, 0, "a wooden door");
    not_heard(&mut dictation, 1);
    say(&mut dictation, 2, ENGLISH.left_window);
    let step = say(&mut dictation, 3, ENGLISH.no_right);
    assert!(not_carried_out(&step).is_empty());
    assert_eq!(corrections(&step), 1);
    still_whole(&dictation);
}
