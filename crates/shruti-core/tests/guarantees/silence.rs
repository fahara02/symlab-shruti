//! Silence, short words and provisional answers. A recogniser that hears nothing ends the part
//! at once, and nobody else is asked; a part too short for every recogniser is not sent to
//! any. Whether that is silence or something not understood depends on what the host heard:
//! a spoken "no" lasts a fifth of a second and can decide a meaning, so a part with a voice in
//! it never vanishes unseen. Silence is no phrase: it ends as not heard for the reason
//! `Unvoiced`, with its range, and keeps nothing from being ready; a part without a voice is
//! heard with no word list, and words written for it anyway are marked `from_unvoiced`. A
//! recogniser may also call its own answer provisional, and its words are then shown to be
//! checked, through to the placed items.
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

/// A tenth of a second at 16 kHz.
const TENTH: usize = 1_600;

/// Sends a whole part, then its cut saying whether a voice was heard; returns every step.
fn say(
    dictation: &mut Dictation,
    (part, start): (u32, u64),
    length: usize,
    voiced: bool,
) -> Vec<Step> {
    let mut steps: Vec<Step> = frames(part, start, length)
        .into_iter()
        .map(|frame| dictation.step(TimeMs(10), &Command::Sound(frame)))
        .collect();
    let cut = Command::Cut {
        part: PartNo(part),
        part_start: SampleOffset(start),
        length: Samples(length as u64),
        voiced,
    };
    steps.push(dictation.step(TimeMs(10), &cut));
    steps
}

/// A dictation with live words off and the settings changed by `change`.
fn begin(change: impl FnOnce(&mut SettingsDraft)) -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        change(draft);
    })
    .0
}

/// Answers a wish with text, provisional or not.
fn answer(dictation: &mut Dictation, wish: WishId, text: &str, provisional: bool) -> Step {
    let answer = WishAnswer::Heard {
        text: Spoken::new(text.to_owned()),
        confidence: None,
        provisional,
    };
    dictation.step(TimeMs(20), &Command::Result { wish, answer })
}

/// The wishes forgotten in a step.
fn forgotten(step: &Step) -> Vec<WishId> {
    step.wishes
        .iter()
        .filter_map(|wish| match wish {
            Wish::Forget(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// The parts not heard, with their reasons, among a dictation's events.
fn not_heard(dictation: &Dictation) -> Vec<NotHeard> {
    dictation
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::NotHeard(not_heard) => Some(not_heard.clone()),
            _ => None,
        })
        .collect()
}

/// True when the history names part 0 as not heard for `reason`.
fn history_names(dictation: &Dictation, reason: NotHeardReason) -> bool {
    history(dictation.events()).iter().any(|entry| {
        entry.what
            == Happened::NotHeard {
                part: PartNo(0),
                reason,
            }
    })
}

// covers: REQ-QUIET-001
#[test]
fn an_empty_answer_without_a_voice_is_silence_and_nobody_else_is_asked() {
    for text in ["", "   "] {
        let mut dictation = begin(|_| {});
        let steps = say(&mut dictation, (0, 0), 8 * TENTH, false);
        let asked = hear_wishes(&steps);
        assert_eq!(asked.len(), 1, "one recogniser asked");
        let step = answer(&mut dictation, asked[0].id, text, false);
        assert!(
            hear_wishes(&[step]).is_empty(),
            "the next recogniser is not asked"
        );
        assert!(phrases(&dictation).is_empty(), "no phrase from silence");
        let ended = not_heard(&dictation);
        assert_eq!(ended.len(), 1, "the part ends at once");
        assert_eq!(ended[0].reason, NotHeardReason::Unvoiced, "as silence");
        assert_eq!(
            (ended[0].start, ended[0].length),
            (SampleOffset(0), Samples(8 * TENTH as u64)),
            "with its range, so every sample is accounted for"
        );
        let readiness = dictation.readiness();
        assert!(
            readiness.ready && readiness.not_heard.is_empty(),
            "silence keeps nothing from being ready: {readiness:?}"
        );
        assert!(history_names(&dictation, NotHeardReason::Unvoiced));
    }
}

// covers: REQ-QUIET-001
#[test]
fn an_empty_answer_ends_a_second_hearing_too() {
    let mut dictation = begin(|draft| draft.second_hearing = true);
    let steps = say(&mut dictation, (0, 0), 8 * TENTH, false);
    let asked = hear_wishes(&steps);
    assert_eq!(asked.len(), 2, "both hearings asked");
    let step = answer(&mut dictation, asked[0].id, "", false);
    assert_eq!(
        forgotten(&step),
        vec![asked[1].id],
        "the second hearing is forgotten"
    );
    assert!(hear_wishes(&[step]).is_empty());
    assert!(phrases(&dictation).is_empty());
    assert_eq!(not_heard(&dictation)[0].reason, NotHeardReason::Unvoiced);
    let late = answer(&mut dictation, asked[1].id, "left side", false);
    assert_eq!(late.answer, Answer::Ignored(Ignored::LateAnswer));
    assert!(
        phrases(&dictation).is_empty(),
        "a late answer changes nothing"
    );
    assert_eq!(not_heard(&dictation).len(), 1);
}

// covers: REQ-QUIET-007
#[test]
fn a_part_without_a_voice_is_heard_with_no_word_list() {
    let mut dictation = begin(|_| {});
    let quiet = hear_wishes(&say(&mut dictation, (0, 0), 8 * TENTH, true));
    assert_eq!(
        quiet[0].words.as_ref(),
        ["listed".to_owned()],
        "quiet speech"
    );
    assert!(quiet[0].voiced);
    answer(&mut dictation, quiet[0].id, "listed", false);
    let silent = hear_wishes(&say(&mut dictation, (1, 12_800), 8 * TENTH, false));
    assert_eq!(
        silent.len(),
        1,
        "a part without a voice is still asked about"
    );
    assert!(silent[0].words.is_empty(), "with no word list");
    assert!(!silent[0].voiced);
}

/// Whether each phrase of these events came from a part without a voice.
fn unvoiced_marks(events: &[Event]) -> Vec<bool> {
    let phrases = events.iter().filter_map(|event| match &event.kind {
        EventKind::Phrase(phrase) => Some(phrase.from_unvoiced),
        _ => None,
    });
    phrases.collect()
}

// covers: REQ-QUIET-008
#[test]
fn words_written_for_a_part_without_a_voice_are_marked_and_journaled() {
    let mut dictation = begin(|_| {});
    let asked = hear_wishes(&say(&mut dictation, (0, 0), 8 * TENTH, false));
    answer(&mut dictation, asked[0].id, "left side", false);
    let written = phrases(&dictation);
    assert_eq!(written[0].text.as_str(), "left side", "the words stay");
    assert!(written[0].from_unvoiced, "marked");
    let voiced = hear_wishes(&say(&mut dictation, (1, 12_800), 8 * TENTH, true));
    answer(&mut dictation, voiced[0].id, "right side", false);
    let silent = hear_wishes(&say(&mut dictation, (2, 25_600), 8 * TENTH, false));
    answer(&mut dictation, silent[0].id, "", false);
    assert_eq!(unvoiced_marks(dictation.events()), vec![true, false]);
    let tags = dictation
        .events()
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Phrase(_) => Some(event.kind.tag()),
            _ => None,
        });
    assert_eq!(tags.collect::<Vec<u8>>(), vec![23, 3], "a tag of its own");
    let read = decode_events(dictation.encoded().bytes()).unwrap();
    assert_eq!(read, dictation.events(), "read back unchanged");
    assert_eq!(unvoiced_marks(&read), vec![true, false]);
    assert!(read.iter().any(|event| matches!(&event.kind,
        EventKind::NotHeard(ended) if ended.reason == NotHeardReason::Unvoiced)));
}

// covers: REQ-QUIET-002
#[test]
fn an_empty_answer_with_a_voice_is_not_understood_and_must_be_looked_at() {
    let mut dictation = begin(|_| {});
    let steps = say(&mut dictation, (0, 0), 8 * TENTH, true);
    let asked = hear_wishes(&steps);
    let step = answer(&mut dictation, asked[0].id, "", false);
    assert!(
        hear_wishes(&[step]).is_empty(),
        "the next recogniser is not asked"
    );
    assert!(phrases(&dictation).is_empty());
    let ended = not_heard(&dictation);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].reason, NotHeardReason::EmptyAnswer);
    assert_eq!(ended[0].start, SampleOffset(0));
    assert_eq!(ended[0].length, Samples(8 * TENTH as u64));
    let readiness = dictation.readiness();
    assert_eq!(readiness.not_heard, vec![PartNo(0)]);
    assert!(!readiness.ready);
    assert!(history_names(&dictation, NotHeardReason::EmptyAnswer));
}

// covers: REQ-QUIET-003
#[test]
fn a_part_shorter_than_a_recognisers_shortest_goes_to_the_next() {
    let mut dictation = begin(|draft| draft.recognisers[0].shortest_ms = 500);
    let steps = say(&mut dictation, (0, 0), TENTH, true);
    let asked = hear_wishes(&steps);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].recogniser, RecogniserNo(1), "the first is skipped");
    answer(&mut dictation, asked[0].id, "no", false);
    assert_eq!(phrases(&dictation)[0].text.as_str(), "no");
    let steps = say(&mut dictation, (1, 16_000), 8 * TENTH, true);
    assert_eq!(
        hear_wishes(&steps)[0].recogniser,
        RecogniserNo(0),
        "a long part is sent"
    );
}

// covers: REQ-QUIET-003
#[test]
fn a_shortest_length_is_bounded() {
    let mut draft = draft();
    draft.recognisers[0].shortest_ms = 10_001;
    let problems = Settings::check(&draft).unwrap_err();
    assert!(problems.contains(&SettingsProblem::OutOfRange {
        name: "shortest_ms",
        value: 10_001
    }));
    draft.recognisers[0].shortest_ms = 10_000;
    assert!(Settings::check(&draft).is_ok());
}

/// Every recogniser wants half a second.
fn all_want_half_a_second(draft: &mut SettingsDraft) {
    for recogniser in &mut draft.recognisers {
        recogniser.shortest_ms = 500;
    }
}

// covers: REQ-QUIET-004
#[test]
fn a_part_too_short_for_everyone_without_a_voice_is_silence() {
    let mut dictation = begin(all_want_half_a_second);
    let steps = say(&mut dictation, (0, 0), TENTH, false);
    assert!(hear_wishes(&steps).is_empty(), "nobody is sent it");
    let ended = not_heard(&dictation);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].reason, NotHeardReason::Unvoiced);
    assert_eq!(
        (ended[0].start, ended[0].length),
        (SampleOffset(0), Samples(TENTH as u64))
    );
    assert!(phrases(&dictation).is_empty());
    assert!(dictation.readiness().ready);
}

// covers: REQ-QUIET-004
#[test]
fn a_part_too_short_for_everyone_with_a_voice_is_not_understood() {
    let mut dictation = begin(all_want_half_a_second);
    let steps = say(&mut dictation, (0, 0), TENTH, true);
    assert!(hear_wishes(&steps).is_empty(), "nobody is sent it");
    let ended = not_heard(&dictation);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].reason, NotHeardReason::TooShort);
    assert_eq!(
        (ended[0].start, ended[0].length),
        (SampleOffset(0), Samples(TENTH as u64))
    );
    let readiness = dictation.readiness();
    assert_eq!(readiness.not_heard, vec![PartNo(0)]);
    assert!(!readiness.ready, "something was said here: {readiness:?}");
    assert!(history_names(&dictation, NotHeardReason::TooShort));
    let steps = say(&mut dictation, (1, 16_000), 8 * TENTH, true);
    assert_eq!(
        hear_wishes(&steps).len(),
        1,
        "the next part is heard normally"
    );
}

// covers: REQ-QUIET-005
#[test]
fn a_provisional_answer_is_shown_to_be_checked_in_its_items() {
    let mut dictation = begin(|_| {});
    let steps = say(&mut dictation, (0, 0), 8 * TENTH, true);
    let asked = hear_wishes(&steps);
    assert_eq!(asked[0].recogniser, RecogniserNo(0), "not the fallback");
    let step = answer(&mut dictation, asked[0].id, "the left side", true);
    let written = phrases(&dictation);
    assert!(written[0].doubt.provisional, "the recogniser said so");
    let place = place_wishes(&[step]);
    assert_eq!(place.len(), 1);
    let proposal = place_everything(dictation.board());
    let placed = dictation.step(
        TimeMs(30),
        &Command::Result {
            wish: place[0].id,
            answer: WishAnswer::Placed(proposal),
        },
    );
    assert_eq!(placed.answer, Answer::Taken);
    let items = &dictation.board().items;
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|item| item.certainty == Certainty::ToConfirm),
        "the placer said certain; the words are provisional"
    );
    assert!(!dictation.readiness().ready);
}

// covers: REQ-QUIET-005
#[test]
fn an_answer_not_called_provisional_is_settled() {
    let mut dictation = begin(|_| {});
    let steps = say(&mut dictation, (0, 0), 8 * TENTH, true);
    let asked = hear_wishes(&steps);
    answer(&mut dictation, asked[0].id, "the left side", false);
    assert!(!phrases(&dictation)[0].doubt.provisional);
}
