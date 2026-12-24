//! Hearing a part better: the words of the field the cursor stands in go with a hearing, a part
//! answered in another language's script is heard again in that language, and a decisive
//! difference between two hearings is put to a third recogniser before the person is asked.
//! This file attacks the edges: words of another script in a field, a list over its limit, a
//! switch that would repeat or undo itself, a third hearing that never comes or comes too late,
//! and a third hearing that agrees with neither.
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
const CLOUD: RecogniserNo = RecogniserNo(0);

fn focus_on(dictation: &mut Dictation, field: &str) {
    let focus = Focus {
        field: Some(FieldId(field.to_owned())),
        row: 0,
        only: false,
    };
    assert_eq!(
        dictation.step(TimeMs(1), &Command::Focus(focus)).answer,
        Answer::Taken
    );
}

fn refusals(step: &Step) -> Vec<AnswerFault> {
    step.failures
        .iter()
        .filter_map(|failure| match failure {
            Failure::AnswerRefused { why, .. } => Some(*why),
            _ => None,
        })
        .collect()
}

fn questions(dictation: &Dictation) -> Vec<Question> {
    dictation.board().questions.values().cloned().collect()
}

// covers: REQ-DOUBT-011, REQ-DOUBT-006
#[test]
fn a_hearing_carries_the_words_of_the_field_in_focus_in_its_own_script_only() {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        let words = ["dust", "বাম", "listed", "dust"];
        draft.layout.fields[1].words = words.map(str::to_owned).to_vec();
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    assert_eq!(
        &*hear_wishes(&steps)[0].words,
        ["listed".to_owned()],
        "no cursor"
    );
    focus_on(&mut dictation, "summary");
    let steps = speak(&mut dictation, 10, 1, 100_000, SECOND);
    let wishes = hear_wishes(&steps);
    let words: Vec<&str> = wishes[0].words.iter().map(String::as_str).collect();
    assert_eq!(
        words,
        ["listed", "dust"],
        "once each, and nothing in another script"
    );
    dictation.step(
        TimeMs(20),
        &Command::Language {
            code: "bn".to_owned(),
        },
    );
    let steps = speak(&mut dictation, 30, 2, 200_000, SECOND);
    let wish = &hear_wishes(&steps)[0];
    assert_eq!(wish.language, "bn");
    assert_eq!(
        &*wish.words,
        ["বাম".to_owned()],
        "a Bangla hearing gets the Bangla word"
    );
}

// covers: REQ-DOUBT-011, REQ-BOUND-002
#[test]
fn the_fields_words_stay_within_the_word_list_limit() {
    let max = defaults::WORD_LIST_MAX.default as usize;
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.languages[0].words = (0..max).map(|index| format!("word{index}")).collect();
        draft.layout.fields[1].words = vec!["dust".to_owned(), "seen".to_owned()];
    });
    focus_on(&mut dictation, "summary");
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let words = &hear_wishes(&steps)[0].words;
    assert_eq!(words.len(), max, "never more than the limit");
    assert!(words.contains(&"dust".to_owned()) && words.contains(&"seen".to_owned()));
    assert_eq!(
        words[0], "word0",
        "the language's words fill the rest, in order"
    );
}

fn switching(draft: &mut SettingsDraft) {
    draft.live_words = false;
    draft.switch_language_by_script = true;
}

// covers: REQ-LANG-001
#[test]
fn an_answer_in_another_languages_script_has_the_part_heard_in_that_language() {
    let (mut dictation, _) = start_with(switching);
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let first = hear_wishes(&steps)[0].clone();
    assert_eq!(first.language, "en");
    let step = heard(&mut dictation, 1, first.id, "বাম দিকে না");
    assert_eq!(refusals(&step), vec![AnswerFault::ForeignScript]);
    let again = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(again.len(), 1, "heard again");
    assert_eq!(
        (again[0].language.as_str(), again[0].recogniser),
        ("bn", CLOUD)
    );
    assert!(
        again[0].words.is_empty(),
        "with the Bangla word list, not the English one"
    );
    heard(&mut dictation, 2, again[0].id, "বাম দিকে না");
    let phrase = phrases(&dictation).pop().unwrap();
    assert_eq!(
        phrase.language, "bn",
        "the phrase records the language it was heard in"
    );
    assert_eq!(phrase.text.as_str(), "বাম দিকে না");
    assert_eq!(
        dictation.board().sources.iter().next().unwrap().1.decisive,
        [false, false, true]
    );
    let steps = speak(&mut dictation, 10, 1, 100_000, SECOND);
    assert_eq!(
        hear_wishes(&steps)[0].language,
        "en",
        "the next part is English again"
    );
}

// covers: REQ-LANG-001
#[test]
fn a_part_switches_once_and_only_while_nothing_is_heard() {
    let (mut dictation, _) = start_with(switching);
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let step = heard(&mut dictation, 1, hear_wishes(&steps)[0].id, "বাম দিকে");
    let bangla = hear_wishes(std::slice::from_ref(&step))[0].clone();
    let step = heard(&mut dictation, 2, bangla.id, "the left side");
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(
        next.len(),
        1,
        "not switched back: the next recogniser is asked"
    );
    assert_eq!(
        (next[0].language.as_str(), next[0].recogniser),
        ("bn", RecogniserNo(1))
    );

    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let step = heard(&mut dictation, 1, hear_wishes(&steps)[0].id, "বাম দিকে");
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(
        next[0].language, "en",
        "off by default: the next recogniser, same language"
    );

    let (mut dictation, _) = start_with(|draft| {
        switching(draft);
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 1, wishes[0].id, "the left side");
    let step = heard(&mut dictation, 2, wishes[1].id, "বাম দিকে");
    assert!(
        hear_wishes(std::slice::from_ref(&step)).is_empty(),
        "one answer was in hand"
    );
    assert_eq!(phrases(&dictation)[0].language, "en");
}

// covers: REQ-LANG-001
#[test]
fn a_script_no_language_fits_is_refused_as_before() {
    let (mut dictation, _) = start_with(switching);
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let step = heard(&mut dictation, 1, hear_wishes(&steps)[0].id, "привет мир");
    let next = hear_wishes(std::slice::from_ref(&step));
    assert_eq!(
        (next[0].language.as_str(), next[0].recogniser),
        ("en", RecogniserNo(1))
    );
}

/// Three recognisers for English (cloud, backup, local), two hearings and a third on dispute.
fn three(draft: &mut SettingsDraft) {
    draft.live_words = false;
    draft.second_hearing = true;
    draft.third_hearing = true;
    let mut backup = RecogniserDraft::new("backup");
    backup.languages = vec!["en".to_owned()];
    draft.recognisers.insert(1, backup);
}

/// Hears a part twice; returns the step of the second answer.
fn twice(dictation: &mut Dictation, first: &str, second: &str) -> Step {
    let steps = speak(dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 2);
    heard(dictation, 1, wishes[0].id, first);
    heard(dictation, 2, wishes[1].id, second)
}

// covers: REQ-DOUBT-012
#[test]
fn a_dispute_is_put_to_a_third_recogniser_and_the_question_names_two_of_three() {
    for (third, recommended) in [
        ("the left door", Some(0)),
        ("the right door", Some(1)),
        ("the L door", None),
        ("the door", None),
    ] {
        let (mut dictation, _) = start_with(three);
        let step = twice(&mut dictation, "the left door", "the right door");
        assert!(
            phrases(&dictation).is_empty(),
            "nothing is written before the third"
        );
        assert!(
            dictation.kept_sound().0 > 0,
            "the part's sound is still held"
        );
        let asked = hear_wishes(std::slice::from_ref(&step));
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].recogniser, RecogniserNo(2));
        heard(&mut dictation, 3, asked[0].id, third);
        let question = questions(&dictation)
            .pop()
            .expect("the person is still asked");
        assert_eq!(question.recommended, recommended, "third: {third}");
        assert!(
            phrases(&dictation)[0].doubt.disputed,
            "nothing is settled by itself"
        );
        assert_eq!(dictation.kept_sound().0, 0);
    }
}

// covers: REQ-DOUBT-012
#[test]
fn a_third_hearing_also_settles_a_word_heard_once() {
    let (mut dictation, _) = start_with(three);
    let step = twice(&mut dictation, "there is water", "there is no water");
    let asked = hear_wishes(std::slice::from_ref(&step));
    heard(&mut dictation, 3, asked[0].id, "there is no water");
    assert_eq!(questions(&dictation)[0].recommended, Some(1));
}

// covers: REQ-DOUBT-012, REQ-WORK-001
#[test]
fn without_a_third_answer_in_time_the_question_is_raised_as_before() {
    let (mut dictation, _) = start_with(three);
    twice(&mut dictation, "the left door", "the right door");
    let budget = defaults::ANSWER_BUDGET_MS.default;
    dictation.step(TimeMs(2 + budget), &Command::Tick);
    let question = questions(&dictation)
        .pop()
        .expect("asked without the third");
    assert_eq!(question.recommended, None);

    let (mut dictation, _) = start_with(|draft| {
        three(draft);
        draft.limits.part_budget_ms = 500;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(&mut dictation, 100, wishes[0].id, "the left door");
    let step = heard(&mut dictation, 500, wishes[1].id, "the right door");
    assert!(
        hear_wishes(std::slice::from_ref(&step)).is_empty(),
        "the budget is over"
    );
    assert_eq!(questions(&dictation)[0].recommended, None);
}

// covers: REQ-DOUBT-012
#[test]
fn no_third_hearing_without_the_setting_a_dispute_or_a_third_recogniser() {
    for change in [
        (|draft: &mut SettingsDraft| {
            three(draft);
            draft.third_hearing = false;
        }) as fn(&mut SettingsDraft),
        |draft| {
            three(draft);
            draft.recognisers.remove(2);
        },
    ] {
        let (mut dictation, _) = start_with(change);
        let step = twice(&mut dictation, "the left door", "the right door");
        assert!(hear_wishes(std::slice::from_ref(&step)).is_empty());
        assert_eq!(questions(&dictation)[0].recommended, None);
    }
    let (mut dictation, _) = start_with(three);
    let step = twice(&mut dictation, "the small door", "the tiny door");
    assert!(
        hear_wishes(std::slice::from_ref(&step)).is_empty(),
        "no decisive difference"
    );
    assert_eq!(phrases(&dictation).len(), 1);
}

// covers: REQ-DOUBT-012, REQ-SAME-003, REQ-SAME-005
#[test]
fn a_recommendation_reads_back_and_rebuilds() {
    let (mut dictation, _) = start_with(three);
    let step = twice(&mut dictation, "the left door", "the right door");
    let asked = hear_wishes(std::slice::from_ref(&step));
    heard(&mut dictation, 3, asked[0].id, "the right door");
    let decoded = decode_events(dictation.encoded().bytes()).unwrap();
    assert_eq!(decoded.as_slice(), dictation.events());
    let rebuilt = Durable::replay(dictation.events()).unwrap();
    assert_eq!(&rebuilt, dictation.durable());
    assert_eq!(
        rebuilt.board.questions.values().next().unwrap().recommended,
        Some(1)
    );
}

// Deliberate breaks:
// - crates/shruti-core/src/dictation/advance.rs, `escalate_disputes` returning at once:
//   `a_dispute_is_put_to_a_third_recogniser_and_the_question_names_two_of_three` fails.
// - crates/shruti-core/src/dictation/results.rs, `switch_language` returning false at once:
//   `an_answer_in_another_languages_script_has_the_part_heard_in_that_language` fails.
// - crates/shruti-core/src/dictation/advance.rs, `words_for` returning `language.words()`:
//   `a_hearing_carries_the_words_of_the_field_in_focus_in_its_own_script_only` fails.
