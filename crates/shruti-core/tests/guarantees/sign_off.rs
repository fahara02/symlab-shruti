//! Before signing, and after: the check that says what still stands between a dictation and the
//! person's signature, and the history read from the event record. The check must miss nothing
//! doubtful and change nothing; the history must name every event, in order, and its `Debug`
//! must hold no word.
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

fn plain() -> Dictation {
    start_with(|draft| draft.live_words = false).0
}

/// Says part `part`; answers its first hearing with `text`.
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

fn answer_placement(dictation: &mut Dictation, step: &Step, proposal: Proposal) -> Step {
    let wish = place_wishes(std::slice::from_ref(step))[0].id;
    let answer = WishAnswer::Placed(proposal);
    dictation.step(TimeMs(5_000), &Command::Result { wish, answer })
}

// covers: REQ-SIGN-001, REQ-SIGN-002
#[test]
fn words_not_placed_keep_a_dictation_from_being_ready_until_they_are() {
    let mut dictation = plain();
    assert!(
        dictation.readiness().ready,
        "nothing said, nothing doubtful"
    );
    let step = say(&mut dictation, 0, "the left door");
    let readiness = dictation.readiness();
    assert!(!readiness.ready);
    let all = Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start: 0, end: 3 },
    };
    assert_eq!(readiness.not_placed, vec![all]);
    let proposal = place_everything(dictation.board());
    answer_placement(&mut dictation, &step, proposal);
    let readiness = dictation.readiness();
    assert!(readiness.ready, "{readiness:?}");
}

// covers: REQ-SIGN-001
#[test]
fn every_kind_of_doubt_is_listed() {
    // Shown not placed, and an instruction, which alone keeps nothing from being ready.
    let mut dictation = plain();
    let step = say(&mut dictation, 0, "comments a small door");
    let mut proposal = place_everything(dictation.board());
    let words = |start, end| Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start, end },
    };
    proposal.items[0].spans = vec![words(1, 3)];
    proposal.items[0].place = Place::NotPlaced;
    proposal.items.insert(
        0,
        ProposedItem {
            keep: None,
            place: Place::Instruction,
            certainty: Certainty::Certain,
            spans: vec![words(0, 1)],
        },
    );
    proposal.items.push(ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty: Certainty::ToConfirm,
        spans: vec![words(3, 4)],
    });
    answer_placement(&mut dictation, &step, proposal);
    let readiness = dictation.readiness();
    assert_eq!(readiness.instructions, vec![ItemId(0)]);
    assert_eq!(readiness.shown_not_placed, vec![ItemId(1)]);
    assert_eq!(readiness.to_confirm, vec![ItemId(2)]);
    assert!(!readiness.ready);

    // An open question.
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "the left door");
    heard(&mut dictation, 2, wishes[1].id, "the right door");
    assert_eq!(dictation.readiness().questions, vec![QuestionId(0)]);
}

// covers: REQ-SIGN-001
#[test]
fn parts_lost_and_parts_still_coming_are_listed() {
    let mut dictation = plain();
    let frame = frames(0, 0, SECOND).remove(0);
    dictation.step(TimeMs(1), &Command::Sound(frame));
    let readiness = dictation.readiness();
    assert_eq!(readiness.awaited, Some((PartNo(0), PartNo(0))));
    assert!(!readiness.ready);

    let mut dictation = plain();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    assert_eq!(dictation.readiness().being_heard, vec![PartNo(0)]);
    let fail = WishAnswer::Failed(WishFailed::Unavailable);
    let wish = hear_wishes(&steps)[0].id;
    let step = dictation.step(
        TimeMs(1),
        &Command::Result {
            wish,
            answer: fail.clone(),
        },
    );
    let wish = hear_wishes(std::slice::from_ref(&step))[0].id;
    dictation.step(TimeMs(2), &Command::Result { wish, answer: fail });
    assert_eq!(dictation.readiness().not_heard, vec![PartNo(0)]);

    let mut dictation = plain();
    let steps = speak(&mut dictation, 0, 1, 100_000, SECOND);
    heard(&mut dictation, 1, hear_wishes(&steps)[0].id, "a door");
    dictation.step(
        TimeMs(2),
        &Command::Stop {
            next_part: PartNo(2),
        },
    );
    dictation.step(TimeMs(60_000), &Command::Tick);
    let readiness = dictation.readiness();
    assert_eq!(readiness.missing, vec![(PartNo(0), PartNo(0))]);
    assert!(!readiness.ready);
}

// covers: REQ-SIGN-002
#[test]
fn the_check_changes_nothing() {
    let mut dictation = plain();
    say(&mut dictation, 0, "the left door");
    let before = dictation.encoded().bytes().to_vec();
    let first = dictation.readiness();
    assert_eq!(dictation.readiness(), first, "same in, same out");
    assert_eq!(dictation.encoded().bytes(), before.as_slice(), "no event");
}

/// A dictation with a phrase, a placement, a question and its answer, and an undo.
fn eventful() -> Dictation {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "zebraword left quokka");
    let step = heard(&mut dictation, 2, wishes[1].id, "zebraword right quokka");
    let proposal = place_everything(dictation.board());
    answer_placement(&mut dictation, &step, proposal);
    let reply = Reply::Typed(Spoken::new("wombat".to_owned()));
    let question = QuestionId(0);
    dictation.step(TimeMs(6_000), &Command::Answer { question, reply });
    dictation.step(TimeMs(7_000), &Command::Undo { part: None });
    dictation
}

// covers: REQ-AUDIT-001
#[test]
fn the_history_tells_what_was_heard_placed_asked_and_changed_in_order() {
    let dictation = eventful();
    let entries = history(dictation.events());
    let what: Vec<&Happened> = entries.iter().map(|entry| &entry.what).collect();
    assert!(matches!(what[0], Happened::Started { language } if language == "en"));
    let heard = what.iter().find_map(|what| match what {
        Happened::Heard { text, language, .. } => Some((text.as_str(), language.as_str())),
        _ => None,
    });
    assert_eq!(heard, Some(("zebraword left quokka", "en")));
    assert!(what.iter().any(|what| matches!(what,
        Happened::Asked { options, .. } if options[1].as_str() == "right")));
    assert!(what.iter().any(|what| matches!(what,
        Happened::Placed { text, new: true, .. } if text.as_str() == "zebraword quokka")));
    assert!(what.iter().any(|what| matches!(what,
        Happened::Answered { reply: Reply::Typed(text), .. } if text.as_str() == "wombat")));
    assert!(
        what.iter()
            .any(|what| matches!(what, Happened::Undone { .. }))
    );
    let seqs: Vec<u64> = entries.iter().map(|entry| entry.seq.0).collect();
    assert!(seqs.windows(2).all(|pair| pair[0] <= pair[1]));
    let mut named = seqs.clone();
    named.dedup();
    assert_eq!(
        named.len(),
        dictation.events().len(),
        "every event is named"
    );
    for (entry, event) in entries.iter().zip(dictation.events()) {
        if entry.seq == event.seq {
            assert_eq!(entry.at, event.at, "with its moment");
        }
    }
}

// covers: REQ-AUDIT-001
#[test]
fn a_spoken_correction_is_told_with_both_texts() {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.languages[0].patterns = vec![CommandPattern {
            command: VoiceCommand::CorrectLast,
            prefix: "no".to_owned(),
            middle: String::new(),
        }];
    });
    say(&mut dictation, 0, "the left door");
    say(&mut dictation, 1, "no right");
    let entries = history(dictation.events());
    let corrected = entries.iter().find_map(|entry| match &entry.what {
        Happened::Corrected { replaced, with, .. } => {
            Some((replaced.as_str().to_owned(), with.as_str().to_owned()))
        }
        _ => None,
    });
    assert_eq!(corrected, Some(("left".to_owned(), "right".to_owned())));
}

// covers: REQ-AUDIT-002, REQ-PRIV-002
#[test]
fn the_history_is_pure_and_its_debug_holds_no_word() {
    let dictation = eventful();
    let entries = history(dictation.events());
    assert_eq!(
        history(dictation.events()),
        entries,
        "same events, same history"
    );
    let shown = format!("{entries:?}");
    for word in ["zebraword", "quokka", "wombat"] {
        assert!(!shown.contains(word), "{word} in the history's Debug");
    }
    let (rebuilt, _) = Dictation::rebuild(dictation.events().to_vec(), TimeMs(9_000)).unwrap();
    let again = history(rebuilt.events());
    assert_eq!(
        &again[..entries.len()],
        entries.as_slice(),
        "a rebuild only adds"
    );
}

// Deliberate breaks:
// - crates/shruti-core/src/dictation/readiness.rs, `not_placed` left empty in
//   `board_readiness`: `words_not_placed_keep_a_dictation_from_being_ready_until_they_are` fails.
// - crates/shruti-core/src/dictation/history.rs, `describe` giving nothing for
//   `EventKind::Placed`: `the_history_tells_what_was_heard_placed_asked_and_changed_in_order`
//   fails.
