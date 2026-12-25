//! Reading only what changed on the board (REQ-PERF-002): the changes since an event, applied in
//! order to an empty board, give the board after every step of the seeded runs, through undos,
//! late and refused answers, refused placements, the person's edits and rebuilds from the
//! journal (the observer of `support::checks` checks it at every step). An event not reached yet
//! answers "read the whole board", never a partial list. The answer holds only what changed.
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
use support::world::World;

// covers: REQ-PERF-002
#[test]
fn changes_applied_in_order_give_the_board_after_every_step_of_the_seeded_runs() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..400 {
        seen.extend(World::new(seed, 3).run().seen);
    }
    // A spoken correction is carried out only when certain (REQ-FIX-004), so it is rarer: more
    // seeds run until one is reached.
    for seed in 400..4_000 {
        if seen.contains("a spoken correction") {
            break;
        }
        seen.extend(World::new(seed, 3).run().seen);
    }
    let needed = [
        "an undo",
        "an edit",
        "an answer",
        "a rebuild",
        "a part not heard",
        "an answer refused",
        "a placement",
        "a question",
        "a spoken correction",
    ];
    let never: Vec<&str> = needed.into_iter().filter(|s| !seen.contains(s)).collect();
    assert!(never.is_empty(), "situations no seed reached: {never:?}");
}

/// A dictation of `parts` phrases, each placed whole into `notes`.
fn placed_dictation(parts: u32) -> Dictation {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.limits.parts_max = 10_000;
    });
    for part in 0..parts {
        let at = u64::from(part) * 10;
        let steps = speak(&mut dictation, at, part, u64::from(part) * 64_000, 16_000);
        let mut places = Vec::new();
        for wish in hear_wishes(&steps) {
            let step = heard(
                &mut dictation,
                at,
                wish.id,
                "the frame near the door is bent.",
            );
            places.extend(place_wishes(&[step]));
        }
        for wish in places {
            let proposal = place_everything(dictation.board());
            let answer = WishAnswer::Placed(proposal);
            let result = Command::Result {
                wish: wish.id,
                answer,
            };
            assert_eq!(dictation.step(TimeMs(at), &result).answer, Answer::Taken);
        }
    }
    dictation
}

fn changes(dictation: &Dictation, since: Seq) -> BoardChanges {
    match dictation.board_changes(since) {
        BoardSince::Changes(changes) => changes,
        BoardSince::ReadWhole { .. } => panic!("ReadWhole for a seen event"),
    }
}

// covers: REQ-PERF-002
#[test]
fn an_event_not_reached_yet_answers_read_the_whole_board() {
    let dictation = placed_dictation(3);
    let last = dictation.durable().last_seq;
    for since in [Seq(last.0 + 1), Seq(last.0 + 1_000), Seq(u64::MAX)] {
        assert_eq!(
            dictation.board_changes(since),
            BoardSince::ReadWhole { seq: last }
        );
    }
    let now = changes(&dictation, last);
    assert!(now.items.is_empty() && now.removed.is_empty() && now.reading.is_empty());
    let whole = changes(&dictation, Seq(0));
    assert_eq!(whole.items.len(), dictation.board().items.len());
    let words: usize = whole.reading.iter().map(|(_, words)| words.len()).sum();
    assert_eq!(words, dictation.board().reading().len());
}

// covers: REQ-PERF-002
#[test]
fn the_changes_of_one_more_phrase_hold_that_phrase_alone() {
    let mut dictation = placed_dictation(200);
    let before = dictation.durable().last_seq;
    let steps = speak(&mut dictation, 5_000, 200, 200 * 64_000, 16_000);
    for wish in hear_wishes(&steps) {
        heard(&mut dictation, 5_000, wish.id, "two panes are cracked.");
    }
    let changed = changes(&dictation, before);
    assert_eq!(changed.reading.len(), 1);
    assert_eq!(changed.reading[0].0, PartNo(200));
    assert_eq!(changed.reading[0].1.len(), 4);
    assert!(changed.items.is_empty() && changed.removed.is_empty());
}

// covers: REQ-PERF-002
#[test]
fn an_undo_changes_its_phrase_and_takes_its_items_off() {
    let mut dictation = placed_dictation(3);
    let before = dictation.durable().last_seq;
    let items_before: Vec<ItemId> = dictation.board().items.iter().map(|i| i.id).collect();
    let step = dictation.step(TimeMs(1_000), &Command::Undo { part: None });
    assert_eq!(step.answer, Answer::Taken);
    let changed = changes(&dictation, before);
    assert_eq!(changed.reading, vec![(PartNo(2), Vec::new())]);
    let gone: Vec<ItemId> = items_before
        .into_iter()
        .filter(|id| dictation.board().items.get(*id).is_none())
        .collect();
    assert_eq!(changed.removed, gone);
}

// covers: REQ-PERF-003
#[test]
fn events_after_an_event_are_the_later_ones() {
    let dictation = placed_dictation(5);
    let events = dictation.events();
    let last = events.last().unwrap().seq;
    for since in [0, 1, 7, last.0 - 1, last.0, last.0 + 5] {
        let expected: Vec<&Event> = events.iter().filter(|e| e.seq.0 > since).collect();
        let found: Vec<&Event> = dictation.events_after(Seq(since)).iter().collect();
        assert_eq!(found, expected, "after {since}");
    }
}
