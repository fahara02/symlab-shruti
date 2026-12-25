//! Text the person typed on at the end of an item: the host sends `Edited` for the item, and
//! every later item stands after it in spoken order, behind the typed words, never inside or
//! before them; a late answer keeps the order.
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

fn start_second() -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    })
    .0
}

/// Part `part` heard as `first`, then as `second`; returns the last step.
fn say(dictation: &mut Dictation, part: u32, first: &str, second: &str) -> Step {
    let at = u64::from(part) * 10;
    let steps = speak(dictation, at, part, u64::from(part) * 100_000, SECOND);
    let wishes = hear_wishes(&steps);
    heard(dictation, at + 1, wishes[0].id, first);
    heard(dictation, at + 2, wishes[1].id, second)
}

/// Answers the placement wishes of a step, and of the steps that answer makes, with every free
/// word in `notes`.
fn place(dictation: &mut Dictation, step: &Step) {
    let mut wishes = place_wishes(std::slice::from_ref(step));
    while let Some(wish) = wishes.pop() {
        let answer = WishAnswer::Placed(place_everything(dictation.board()));
        let next = dictation.step(
            TimeMs(9_000),
            &Command::Result {
                wish: wish.id,
                answer,
            },
        );
        wishes.extend(place_wishes(std::slice::from_ref(&next)));
    }
}

/// The texts of the items in spoken order, the person's marked.
fn in_order(dictation: &Dictation) -> Vec<String> {
    let items = dictation.board().items_in_spoken_order();
    items
        .into_iter()
        .map(|item| match item.owner {
            Owner::Person => format!("[{}]", item.text.as_str()),
            Owner::Engine => item.text.as_str().to_owned(),
        })
        .collect()
}

// covers: REQ-USER-005, REQ-USER-001
#[test]
fn the_next_item_stands_behind_the_typed_words_also_after_a_late_answer() {
    let mut dictation = start_second();
    let step = say(
        &mut dictation,
        0,
        "left window cracked",
        "left window cracked",
    );
    place(&mut dictation, &step);
    let typed_on = dictation.board().items.iter().next().unwrap().clone();
    // The person types "and loose" after the item; the host tells the engine.
    let edited = Command::Edited {
        items: vec![typed_on.id],
    };
    let step = dictation.step(TimeMs(9_100), &edited);
    place(&mut dictation, &step);

    let step = say(
        &mut dictation,
        1,
        "the right door is open",
        "the left door is open",
    );
    assert_eq!(dictation.board().questions.len(), 1, "a question waits");
    place(&mut dictation, &step);
    let step = say(&mut dictation, 2, "frame scratched", "frame scratched");
    place(&mut dictation, &step);
    let before_answer = in_order(&dictation);
    assert_eq!(before_answer.first().unwrap(), "[left window cracked]");
    assert_eq!(
        dictation.board().items.get(typed_on.id).unwrap(),
        &Item {
            owner: Owner::Person,
            ..typed_on.clone()
        },
        "nothing is placed inside the person's item"
    );

    // The late answer: the second option.
    let question = dictation.board().questions.keys().next().copied().unwrap();
    let answered = Command::Answer {
        question,
        reply: Reply::Choose(1),
    };
    let step = dictation.step(TimeMs(9_200), &answered);
    place(&mut dictation, &step);
    let order = in_order(&dictation);
    assert_eq!(
        order.first().unwrap(),
        "[left window cracked]",
        "the typed-on item stays first"
    );
    let text = order.join(" | ");
    let at = |words: &str| {
        text.find(words)
            .unwrap_or_else(|| panic!("{words} in {text}"))
    };
    assert!(at("left window cracked") < at("door"), "{text}");
    assert!(
        at("door") < at("frame scratched"),
        "the answer stands where it was said: {text}"
    );
    let ids_by_id: Vec<ItemId> = dictation.board().items.iter().map(|item| item.id).collect();
    let ids_spoken: Vec<ItemId> = dictation
        .board()
        .items_in_spoken_order()
        .iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(
        ids_by_id.len(),
        ids_spoken.len(),
        "every item has its place"
    );
    let tally = dictation.tally().unwrap();
    assert_eq!(tally.persons, 3);
    let rebuilt = Durable::replay(dictation.events()).unwrap();
    assert_eq!(&rebuilt, dictation.durable());
}

// covers: REQ-USER-005
#[test]
fn words_of_one_phrase_after_the_typed_on_item_stand_after_it() {
    let mut dictation = start_second();
    let step = say(
        &mut dictation,
        0,
        "left window cracked",
        "left window cracked",
    );
    place(&mut dictation, &step);
    let first = dictation.board().items.iter().next().unwrap().id;
    let step = dictation.step(TimeMs(9_100), &Command::Edited { items: vec![first] });
    place(&mut dictation, &step);
    for part in 1..4 {
        let words = format!("frame {part} scratched");
        let step = say(&mut dictation, part, &words, &words);
        place(&mut dictation, &step);
    }
    let order = in_order(&dictation);
    assert_eq!(
        order,
        vec![
            "[left window cracked]".to_owned(),
            "frame 1 scratched".to_owned(),
            "frame 2 scratched".to_owned(),
            "frame 3 scratched".to_owned(),
        ]
    );
}
