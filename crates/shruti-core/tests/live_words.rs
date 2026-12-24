//! Live words: read for open parts only, one reading at a time, after the set amount of new
//! sound; settled words stand still.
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

mod support;

use shruti_core::*;
use support::setup::*;

fn live_wishes(step: &Step) -> Vec<LiveWish> {
    step.wishes
        .iter()
        .filter_map(|wish| match wish {
            Wish::ReadLive(live) => Some(live.clone()),
            Wish::Hear(_) | Wish::Place(_) | Wish::Forget(_) => None,
        })
        .collect()
}

fn live(dictation: &mut Dictation, at: u64, wish: WishId, text: &str) -> Step {
    let answer = WishAnswer::Live {
        text: Spoken::new(text.to_owned()),
    };
    dictation.step(TimeMs(at), &Command::Result { wish, answer })
}

// covers: REQ-LIVE-002
#[test]
fn the_first_reading_comes_after_the_set_sound_and_one_at_a_time() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = true);
    let all = frames(0, 0, 16 * FRAME);
    let mut asked = Vec::new();
    for (index, frame) in all.into_iter().enumerate() {
        let step = dictation.step(TimeMs(index as u64 * 100), &Command::Sound(frame));
        for wish in live_wishes(&step) {
            asked.push((index, wish));
        }
    }
    // 1200 ms of sound at 16 kHz is 12 frames; the first reading is asked with the 12th frame,
    // and no other while it is awaited.
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, 11);
    assert_eq!(asked[0].1.sound.len(), 12 * FRAME);
}

// covers: REQ-LIVE-001, REQ-LIVE-002
#[test]
fn readings_follow_new_sound_and_settle_words() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = true);
    let mut texts = ["the left", "the left kid", "the left engine is"].into_iter();
    let mut settled = Vec::new();
    for (index, frame) in frames(0, 0, 40 * FRAME).into_iter().enumerate() {
        let at = index as u64 * 100;
        let step = dictation.step(TimeMs(at), &Command::Sound(frame));
        for wish in live_wishes(&step) {
            if let Some(text) = texts.next() {
                let answered = live(&mut dictation, at + 10, wish.id, text);
                settled.extend(
                    answered
                        .live
                        .iter()
                        .map(|words| words.settled.as_str().to_owned()),
                );
            }
        }
    }
    assert_eq!(settled, vec!["", "the left", "the left"]);
}

// covers: REQ-LIVE-002
#[test]
fn a_cut_part_gets_no_more_readings() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = true);
    let steps = speak(&mut dictation, 0, 0, 0, 20 * FRAME);
    let readings: usize = steps.iter().map(|step| live_wishes(step).len()).sum();
    assert_eq!(readings, 1, "only one reading while the first is awaited");
    let after = dictation.step(TimeMs(10_000), &Command::Tick);
    assert!(live_wishes(&after).is_empty());
}

// covers: REQ-LIVE-002
#[test]
fn live_words_are_off_when_the_settings_say_so() {
    let mut dictation = start();
    let steps = speak(&mut dictation, 0, 0, 0, 30 * FRAME);
    assert!(steps.iter().all(|step| live_wishes(step).is_empty()));
}
