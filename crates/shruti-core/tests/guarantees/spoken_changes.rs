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

/// English and Bangla with the longer words that hide a decisive word, from the guide.
fn with_hidden(draft: &mut SettingsDraft) {
    with_commands(draft);
    draft.languages[0].hidden_decisive = ["left-to-right", "rightward", "leftward"]
        .map(str::to_owned)
        .to_vec();
    draft.languages[1].hidden_decisive = ["ডানদিকটা", "বামপাশে"].map(str::to_owned).to_vec();
}

/// Says `before` (when given) as part 0 and `said` after it; the command's step.
fn after(
    change: fn(&mut SettingsDraft),
    code: &str,
    before: &[&str],
    said: &str,
) -> (Dictation, Step) {
    let (mut dictation, _) = start_with(change);
    if code != "en" {
        dictation.step(
            TimeMs(1),
            &Command::Language {
                code: code.to_owned(),
            },
        );
    }
    for (part, text) in before.iter().enumerate() {
        say(&mut dictation, part as u32, text);
    }
    let step = say(&mut dictation, before.len() as u32, said);
    (dictation, step)
}

/// The reason a change was not carried out, and that its words stayed.
fn reason_of(dictation: &Dictation, step: &Step, said: &str) -> NotCarriedOut {
    let changes = not_carried_out(step);
    assert_eq!(changes.len(), 1, "{said}: one change not carried out");
    assert_eq!(corrections(step), 0, "{said}: no silent guess");
    let part = changes[0].part;
    assert!(
        dictation.durable().phrases.contains(&part),
        "{said}: its words never vanish"
    );
    assert!(reading(dictation).ends_with(said), "{said}: its words stay");
    assert_eq!(dictation.board().unmade.get(&part), Some(&changes[0]));
    still_whole(dictation);
    changes[0].reason.clone()
}

// covers: REQ-FIX-001, REQ-FIX-004
#[test]
fn a_change_with_no_target_says_so() {
    for (code, before, said) in [
        ("en", &[][..], "No, right."),
        ("en", &["A wooden door."][..], "No, right."),
        ("en", &["A wooden door."][..], "Change left to right."),
        ("bn", &[][..], "না, ডান।"),
        ("bn", &["কাঠের দরজা।"][..], "না, ডান।"),
        ("bn", &["কাঠের দরজা।"][..], "বদলাও বাম কে ডান।"),
    ] {
        let (dictation, step) = after(with_commands, code, before, said);
        assert_eq!(
            reason_of(&dictation, &step, said),
            NotCarriedOut::NoTarget,
            "{said}"
        );
    }
}

// covers: REQ-FIX-001, REQ-FIX-004
#[test]
fn a_change_with_several_targets_says_so() {
    for (code, before, said) in [
        ("en", "Left window and right door.", "No, right."),
        ("en", "Left window and left door.", "Change left to right."),
        ("bn", "বাম জানালা আর ডান দরজা।", "না, ডান।"),
        ("bn", "বাম জানালা আর বাম দরজা।", "বদলাও বাম কে ডান।"),
    ] {
        let (dictation, step) = after(with_commands, code, &[before], said);
        let reason = reason_of(&dictation, &step, said);
        assert_eq!(reason, NotCarriedOut::SeveralTargets, "{said}");
    }
}

// covers: REQ-FIX-001, REQ-FIX-004
#[test]
fn a_change_to_the_same_value_says_so() {
    for (code, before, said) in [
        ("en", "Right window.", "No, right."),
        ("en", "Right window.", "Change right to right."),
        ("bn", "ডান জানালা।", "না, ডান।"),
        ("bn", "ডান জানালা।", "বদলাও ডান কে ডান।"),
    ] {
        let (dictation, step) = after(with_commands, code, &[before], said);
        let reason = reason_of(&dictation, &step, said);
        assert_eq!(reason, NotCarriedOut::AlreadyThatValue, "{said}");
    }
}

// covers: REQ-FIX-001, REQ-FIX-004, REQ-FIX-005
#[test]
fn a_decisive_word_hidden_in_a_longer_one_says_so() {
    for (code, before, said, hidden) in [
        (
            "en",
            "A left-to-right crack.",
            "No, right.",
            "left-to-right",
        ),
        (
            "en",
            "The rightward frame is loose.",
            "No, left.",
            "rightward",
        ),
        (
            "en",
            "A left-to-right crack.",
            "Change left to right.",
            "left-to-right",
        ),
        ("bn", "জানালার ডানদিকটা ফাটা।", "না, বাম।", "ডানদিকটা"),
        ("bn", "বামপাশে ফাটল।", "না, ডান।", "বামপাশে"),
        ("bn", "বামপাশে ফাটল।", "বদলাও বাম কে ডান।", "বামপাশে"),
    ] {
        let (dictation, step) = after(with_hidden, code, &[before], said);
        let word = Spoken::new(hidden.to_owned());
        let reason = reason_of(&dictation, &step, said);
        assert_eq!(reason, NotCarriedOut::HiddenInLongerWord { word }, "{said}");
    }
}

// covers: REQ-FIX-005
#[test]
fn without_the_list_a_longer_word_is_no_target() {
    let (dictation, step) = after(
        with_commands,
        "en",
        &["The rightward frame is loose."],
        "No, left.",
    );
    let reason = reason_of(&dictation, &step, "No, left.");
    assert_eq!(reason, NotCarriedOut::NoTarget);
}

// covers: REQ-FIX-005
#[test]
fn agreement_is_never_a_change() {
    fn with_bangla_agreement(draft: &mut SettingsDraft) {
        with_commands(draft);
        // "ঠিক" is decisive here, so only the agreement keeps "না, ঠিক।" from being a change.
        draft.languages[1].decisive.push("ঠিক".to_owned());
        draft.languages[1].agreements = Some(vec!["ঠিক আছে".to_owned(), "ঠিক".to_owned()]);
    }
    for (code, before, said) in [
        ("en", "Crack in the left window.", "No, that's right."),
        (
            "en",
            "Crack in the left window.",
            "No, that\u{2019}s right.",
        ),
        ("en", "Crack in the left window.", "No, that is right."),
        ("en", "Crack in the left window.", "No, correct."),
        ("bn", "বাম জানালায় ফাটল।", "না, ঠিক আছে।"),
        ("bn", "বাম জানালায় ফাটল।", "না, ঠিক।"),
    ] {
        let (dictation, step) = after(with_bangla_agreement, code, &[before], said);
        assert!(not_carried_out(&step).is_empty(), "{said}: agreement");
        assert_eq!(corrections(&step), 0, "{said}: never a change");
        assert_eq!(reading(&dictation), format!("{before} {said}"), "{said}");
        still_whole(&dictation);
    }
}

// covers: REQ-FIX-004
#[test]
fn a_certain_change_is_still_carried_out() {
    for (code, before, said, now) in [
        (
            "en",
            "Crack in the left window.",
            "No, right.",
            "Crack in the right. window.",
        ),
        (
            "en",
            "Crack in the left window.",
            "Change left to right.",
            "Crack in the right. window.",
        ),
        ("bn", "বাম জানালায় ফাটল।", "না, ডান।", "ডান। জানালায় ফাটল।"),
        ("bn", "বাম জানালায় ফাটল।", "বদলাও বাম কে ডান।", "ডান। জানালায় ফাটল।"),
    ] {
        let (dictation, step) = after(with_hidden, code, &[before], said);
        assert!(not_carried_out(&step).is_empty(), "{said}");
        assert_eq!(corrections(&step), 1, "{said}");
        assert_eq!(reading(&dictation), now, "{said}");
        still_whole(&dictation);
    }
}

// covers: REQ-FIX-006
#[test]
fn a_carried_out_change_of_a_decisive_word_is_marked_to_confirm_with_both_readings() {
    for words in [ENGLISH, BANGLA] {
        for said in [words.no_right, words.change] {
            let mut dictation = dictation(words);
            let step = say(&mut dictation, 0, words.left_window);
            place(&mut dictation, &step);
            let step = say(&mut dictation, 1, said);
            assert_eq!(corrections(&step), 1, "{said}");
            let readings = dictation.board().changed_readings();
            assert_eq!(readings.len(), 1, "{said}");
            assert_eq!(readings[0].now.as_str(), words.right, "{said}");
            assert_eq!(readings[0].was.as_str(), words.left, "{said}");
            let page = format!(
                "{} (was {})",
                readings[0].now.as_str(),
                readings[0].was.as_str()
            );
            assert_eq!(page, format!("{} (was {})", words.right, words.left));
            place(&mut dictation, &step);
            let changed = dictation
                .board()
                .items
                .iter()
                .find(|item| {
                    item.spans
                        .iter()
                        .any(|span| span.source == readings[0].source)
                })
                .expect("the new word is placed")
                .clone();
            assert_eq!(changed.certainty, Certainty::ToConfirm, "{said}");
            let readiness = dictation.readiness();
            assert!(readiness.to_confirm.contains(&changed.id), "{said}");
            assert!(!readiness.ready, "{said}: not ready until confirmed");
            still_whole(&dictation);
        }
    }
}

// covers: REQ-FIX-006
#[test]
fn a_change_of_words_that_are_not_decisive_needs_no_mark() {
    for (code, before, said) in [
        ("en", "Crack in the left window.", "Change window to door."),
        ("bn", "বাম জানালায় ফাটল।", "বদলাও জানালায় কে দরজায়।"),
    ] {
        let words = if code == "en" { ENGLISH } else { BANGLA };
        let mut dictation = dictation(words);
        say(&mut dictation, 0, before);
        let step = say(&mut dictation, 1, said);
        assert_eq!(corrections(&step), 1, "{said}");
        assert!(dictation.board().changed_readings().is_empty(), "{said}");
        still_whole(&dictation);
    }
}

// covers: REQ-FIX-003, REQ-FIX-006
#[test]
fn a_change_carried_out_on_late_text_is_marked_too() {
    let (mut dictation, _) = across_a_part_not_heard(BANGLA, BANGLA.no_right);
    late_text(&mut dictation, 1, BANGLA.left_window);
    let readings = dictation.board().changed_readings();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].was.as_str(), BANGLA.left);
    still_whole(&dictation);
}

/// Part 0 placed and its item edited by the person; returns the item's id.
fn edited_part_0(dictation: &mut Dictation, words: Words) -> ItemId {
    let step = say(dictation, 0, words.left_window);
    place(dictation, &step);
    let item = dictation.board().items.iter().next().unwrap().id;
    let edited = dictation.step(TimeMs(9_100), &Command::Edited { items: vec![item] });
    place(dictation, &edited);
    item
}

// covers: REQ-FIX-001, REQ-FIX-007
#[test]
fn a_change_of_a_persons_item_belongs_to_the_person_and_only_it_is_refused() {
    for words in [ENGLISH, BANGLA] {
        for said in [words.no_right, words.change] {
            let mut dictation = dictation(words);
            let item = edited_part_0(&mut dictation, words);
            let step = say(&mut dictation, 1, said);
            let reason = reason_of(&dictation, &step, said);
            assert_eq!(
                reason,
                NotCarriedOut::BelongsToPerson { item: Some(item) },
                "{said}"
            );
            assert_eq!(
                dictation.board().items.get(item).unwrap().text.as_str(),
                words.left_window,
                "{said}: the person's item is untouched"
            );
            let placed = place(&mut dictation, &step);
            assert!(
                matches!(placed.answer, Answer::Taken),
                "{said}: everything else is accepted"
            );
            let texts: Vec<&str> = dictation
                .board()
                .items
                .iter()
                .map(|item| item.text.as_str())
                .collect();
            assert_eq!(texts, vec![words.left_window, said], "{said}");
            still_whole(&dictation);
        }
    }
}

// covers: REQ-FIX-007
#[test]
fn a_change_never_skips_a_persons_words_for_older_ones() {
    let mut dictation = dictation(ENGLISH);
    let step = say(&mut dictation, 0, "Left frame.");
    place(&mut dictation, &step);
    let step = say(&mut dictation, 1, ENGLISH.left_window);
    place(&mut dictation, &step);
    let held = dictation
        .board()
        .items
        .iter()
        .find(|item| item.spans[0].source == Source::Part(PartNo(1)))
        .unwrap()
        .id;
    dictation.step(TimeMs(9_100), &Command::Edited { items: vec![held] });
    let step = say(&mut dictation, 2, ENGLISH.change);
    let reason = reason_of(&dictation, &step, ENGLISH.change);
    assert_eq!(reason, NotCarriedOut::BelongsToPerson { item: Some(held) });
}

// covers: REQ-FIX-007
#[test]
fn a_change_of_words_a_question_waits_on_says_so() {
    let (mut dictation, _) = start_with(|draft| {
        with_commands(draft);
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "the left door");
    heard(&mut dictation, 2, wishes[1].id, "the right door");
    let question = *dictation.board().questions.keys().next().unwrap();
    let steps = speak(&mut dictation, 10, 1, 100_000, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 11, wishes[0].id, "no right");
    let step = heard(&mut dictation, 12, wishes[1].id, "no right");
    let reason = reason_of(&dictation, &step, "no right");
    assert_eq!(reason, NotCarriedOut::WaitsOnQuestion { question });
}

// covers: REQ-FIX-007
#[test]
fn a_change_of_text_the_person_typed_belongs_to_the_person() {
    let (mut dictation, _) = start_with(|draft| {
        with_commands(draft);
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "the left door");
    heard(&mut dictation, 2, wishes[1].id, "the right door");
    let question = *dictation.board().questions.keys().next().unwrap();
    let reply = Reply::Typed(Spoken::new("left".to_owned()));
    let answered = dictation.step(TimeMs(3), &Command::Answer { question, reply });
    assert!(matches!(answered.answer, Answer::Taken));
    let steps = speak(&mut dictation, 10, 1, 100_000, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 11, wishes[0].id, "no right");
    let step = heard(&mut dictation, 12, wishes[1].id, "no right");
    assert!(dictation.fault().is_none(), "the dictation keeps working");
    let reason = reason_of(&dictation, &step, "no right");
    assert_eq!(reason, NotCarriedOut::BelongsToPerson { item: None });
}
