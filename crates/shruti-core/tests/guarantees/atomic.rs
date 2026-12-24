//! Guarantee 4, Atomic: a phrase is there with its words and its places, or not at all; a
//! placement changes all its items or none. This file sends placements that are right in every
//! item but one (the last, or a random one) and checks that nothing at all changed; it checks
//! that a phrase and its questions are committed in one step, also when the phrase waited for an
//! earlier part; and it breaks the core's own rules through a crafted journal, to see that the
//! step commits nothing and every later command answers with the fault.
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
#![allow(clippy::too_many_lines, clippy::cognitive_complexity)]
#![allow(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::rng::Rng;
use support::setup::*;

/// One second of sound at 16 kHz.
const SECOND: usize = 16_000;

/// Everything a refused command must leave as it was.
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    events: Vec<Event>,
    durable: Durable,
    bytes: Vec<u8>,
    kept: Samples,
}

/// Checks that nothing of a snapshot changed; names what did, without printing the state.
fn assert_unchanged(dictation: &Dictation, before: &Snapshot, label: &str) {
    let now = snapshot(dictation);
    assert!(now.events == before.events, "{label}: the events changed");
    assert!(
        now.durable.board == before.durable.board,
        "{label}: the board changed"
    );
    assert!(
        now.durable == before.durable,
        "{label}: the durable state changed"
    );
    assert!(now.bytes == before.bytes, "{label}: the encoding changed");
    assert_eq!(now.kept, before.kept, "{label}: the kept sound changed");
}

fn snapshot(dictation: &Dictation) -> Snapshot {
    Snapshot {
        events: dictation.events().to_vec(),
        durable: dictation.durable().clone(),
        bytes: dictation.encoded().bytes().to_vec(),
        kept: dictation.kept_sound(),
    }
}

/// Speaks a part of one second and answers its first hearing with `text`; returns the step of
/// the answer.
fn hear(dictation: &mut Dictation, at: u64, part: u32, start: u64, text: &str) -> Step {
    let steps = speak(dictation, at, part, start, SECOND);
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 1, "one hearing asked for part {part}");
    heard(dictation, at + 100, wishes[0].id, text)
}

/// The id of the one placement wish of a step.
fn place_wish(step: &Step) -> WishId {
    let wishes = place_wishes(std::slice::from_ref(step));
    assert_eq!(wishes.len(), 1, "one placement asked for");
    wishes[0].id
}

fn field(name: &str, row: u32) -> Place {
    Place::Field {
        field: FieldId(name.to_owned()),
        row,
    }
}

fn span(part: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(part)),
        words: WordRange { start, end },
    }
}

fn item(place: Place, spans: Vec<Span>) -> ProposedItem {
    ProposedItem {
        keep: None,
        place,
        certainty: Certainty::Certain,
        spans,
    }
}

fn placed(dictation: &mut Dictation, at: u64, wish: WishId, items: Vec<ProposedItem>) -> Step {
    let answer = WishAnswer::Placed(Proposal {
        forms: Vec::new(),
        items,
    });
    dictation.step(TimeMs(at), &Command::Result { wish, answer })
}

/// Sends a placement and checks that it was refused for `why` and changed nothing at all.
fn assert_refused_whole(
    dictation: &mut Dictation,
    at: u64,
    wish: WishId,
    items: Vec<ProposedItem>,
    why: PlacementFault,
    label: &str,
) {
    let before = snapshot(dictation);
    let step = placed(dictation, at, wish, items);
    assert_eq!(step.answer, Answer::Taken, "{label}: the answer is taken");
    assert!(
        step.events.is_empty(),
        "{label}: no event: {:?}",
        step.events
    );
    assert_eq!(
        step.failures,
        vec![Failure::PlacementRefused { why }],
        "{label}: refused for its fault"
    );
    assert_unchanged(dictation, &before, label);
    assert_eq!(dictation.fault(), None, "{label}: dictation broken");
}

/// Part 0 heard as five words, with its placement wish.
fn five_words() -> (Dictation, WishId) {
    let mut dictation = start();
    let step = hear(&mut dictation, 0, 0, 0, "the water small dust seen");
    let wish = place_wish(&step);
    (dictation, wish)
}

/// Two good items that hold words 0..3; the last item is the one that varies.
fn good_head() -> Vec<ProposedItem> {
    vec![
        item(field("notes", 0), vec![span(0, 0, 2)]),
        item(field("summary", 0), vec![span(0, 2, 3)]),
    ]
}

/// Last items that are each wrong in exactly one way, with the fault each must give.
fn wrong_last_items() -> Vec<(&'static str, ProposedItem, PlacementFault)> {
    let good = || item(field("notes", 0), vec![span(0, 3, 5)]);
    let mut list = Vec::new();
    let mut with = |label, change: &dyn Fn(&mut ProposedItem), why| {
        let mut wrong = good();
        change(&mut wrong);
        list.push((label, wrong, why));
    };
    with(
        "unknown field",
        &|i| i.place = field("nowhere", 0),
        PlacementFault::UnknownField,
    );
    with(
        "a group itself",
        &|i| i.place = field("rows", 1),
        PlacementFault::UnknownField,
    );
    with(
        "a row in a plain field",
        &|i| i.place = field("notes", 1),
        PlacementFault::BadRow,
    );
    with(
        "no row in a repeating field",
        &|i| i.place = field("name", 0),
        PlacementFault::BadRow,
    );
    with(
        "overlapping span",
        &|i| i.spans = vec![span(0, 1, 4)],
        PlacementFault::WordTwice,
    );
    with(
        "a word twice in the item",
        &|i| i.spans = vec![span(0, 3, 5), span(0, 4, 5)],
        PlacementFault::WordTwice,
    );
    with(
        "span out of range",
        &|i| i.spans = vec![span(0, 3, 9)],
        PlacementFault::SpanOutOfRange,
    );
    with(
        "empty span",
        &|i| i.spans = vec![span(0, 3, 3)],
        PlacementFault::EmptySpan,
    );
    with(
        "no span",
        &|i| i.spans = Vec::new(),
        PlacementFault::EmptySpan,
    );
    with(
        "a part never heard",
        &|i| i.spans = vec![span(7, 0, 1)],
        PlacementFault::SourceGone,
    );
    with(
        "an amendment that does not exist",
        &|i| {
            i.spans = vec![Span {
                source: Source::Amendment(AmendmentNo(0)),
                words: WordRange { start: 0, end: 1 },
            }]
        },
        PlacementFault::SourceGone,
    );
    with(
        "an item to keep that does not exist",
        &|i| i.keep = Some(ItemId(77)),
        PlacementFault::UnknownItem,
    );
    list
}

// covers: REQ-ATOM-001
#[test]
fn a_placement_right_but_for_its_last_item_changes_nothing() {
    for (label, last, why) in wrong_last_items() {
        let (mut dictation, wish) = five_words();
        let mut items = good_head();
        items.push(last);
        assert_refused_whole(&mut dictation, 200, wish, items, why, label);
        assert!(
            dictation.board().items.is_empty(),
            "{label}: an item stands"
        );
        let tally = dictation.tally().unwrap();
        assert_eq!(
            tally.not_placed, 5,
            "{label}: every word is still not placed"
        );
    }
}

// covers: REQ-ATOM-001
#[test]
fn the_same_placement_with_its_last_item_right_is_taken_whole() {
    let (mut dictation, wish) = five_words();
    let mut items = good_head();
    items.push(item(field("amount", 2), vec![span(0, 3, 5)]));
    let step = placed(&mut dictation, 200, wish, items);
    assert!(step.failures.is_empty(), "{:?}", step.failures);
    let changes: Vec<Change> = step
        .events
        .iter()
        .flat_map(|event| match &event.kind {
            EventKind::Placed(placement) => placement.changes.clone(),
            other => panic!("unexpected event {other:?}"),
        })
        .collect();
    assert_eq!(changes.len(), 3, "three items added in one placement");
    assert_eq!(step.events.len(), 1, "one event holds every change");
    assert_eq!(dictation.board().items.len(), 3);
    assert_eq!(dictation.tally().unwrap().in_fields, 5);
}

// covers: REQ-ATOM-001
#[test]
fn a_placement_wrong_in_its_first_or_middle_item_changes_nothing_either() {
    for position in 0..3 {
        for (label, wrong, why) in wrong_last_items() {
            let (mut dictation, wish) = five_words();
            let mut items = good_head();
            items.push(item(field("amount", 1), vec![span(0, 3, 5)]));
            // The wrong item's words are those of the item it replaces, so only its fault differs.
            let mut wrong = wrong;
            if !matches!(
                why,
                PlacementFault::WordTwice | PlacementFault::SpanOutOfRange
            ) && wrong.spans.len() == 1
                && wrong.spans[0].source == Source::Part(PartNo(0))
                && !wrong.spans[0].words.is_empty()
            {
                wrong.spans = items[position].spans.clone();
            }
            items[position] = wrong;
            let before = snapshot(&dictation);
            let step = placed(&mut dictation, 200, wish, items);
            let label = format!("{label} at item {position}");
            assert!(step.events.is_empty(), "{label}: no event");
            assert_eq!(step.failures.len(), 1, "{label}: one failure");
            assert!(
                matches!(step.failures[0], Failure::PlacementRefused { .. }),
                "{label}: refused, {:?}",
                step.failures
            );
            assert_unchanged(&dictation, &before, &label);
        }
    }
}

/// Part 0 placed as one item in `notes`, then part 1 heard, with the placement wish it raised.
fn placed_then_more() -> (Dictation, ItemId, WishId) {
    let (mut dictation, wish) = five_words();
    let items = vec![item(field("notes", 0), vec![span(0, 0, 5)])];
    let step = placed(&mut dictation, 200, wish, items);
    assert_eq!(step.events.len(), 1);
    let first = dictation.board().items.iter().next().unwrap().id;
    let step = hear(&mut dictation, 300, 1, 20_000, "normal seen right");
    (dictation, first, place_wish(&step))
}

// covers: REQ-ATOM-001
#[test]
fn a_wrong_last_item_keeps_every_item_that_was_already_placed() {
    let cases: Vec<(&str, ProposedItem, PlacementFault)> = vec![
        (
            "the kept item kept twice",
            ProposedItem {
                keep: None,
                ..item(field("notes", 0), vec![span(1, 2, 3)])
            },
            PlacementFault::KeptTwice,
        ),
        (
            "a span over the end of the new phrase",
            item(field("notes", 0), vec![span(1, 2, 4)]),
            PlacementFault::SpanOutOfRange,
        ),
        (
            "a word of the kept item again",
            item(field("notes", 0), vec![span(0, 4, 5)]),
            PlacementFault::WordTwice,
        ),
    ];
    for (label, mut last, why) in cases {
        let (mut dictation, first, wish) = placed_then_more();
        if why == PlacementFault::KeptTwice {
            last.keep = Some(first);
        }
        let items = vec![
            ProposedItem {
                keep: Some(first),
                ..item(field("summary", 0), vec![span(0, 0, 5)])
            },
            item(field("amount", 1), vec![span(1, 0, 2)]),
            last,
        ];
        assert_refused_whole(&mut dictation, 400, wish, items, why, label);
        let kept = dictation.board().items.get(first).unwrap();
        assert_eq!(kept.place, field("notes", 0), "{label}: the item moved");
        assert_eq!(dictation.board().items.len(), 1, "{label}: items changed");
    }
}

/// Part 0 placed as two items, the first edited by the person; the placement wish the edit
/// raised, and the two items.
fn persons_first_item() -> (Dictation, WishId, [ItemId; 2]) {
    let (mut dictation, wish) = five_words();
    let items = vec![
        item(field("notes", 0), vec![span(0, 0, 2)]),
        item(field("summary", 0), vec![span(0, 2, 5)]),
    ];
    placed(&mut dictation, 200, wish, items);
    let ids: Vec<ItemId> = dictation.board().items.iter().map(|i| i.id).collect();
    let step = dictation.step(
        TimeMs(300),
        &Command::Edited {
            items: vec![ids[0]],
        },
    );
    assert_eq!(step.answer, Answer::Taken);
    let wish = place_wish(&step);
    (dictation, wish, [ids[0], ids[1]])
}

// covers: REQ-ATOM-001
#[test]
fn a_last_item_with_the_persons_words_changes_nothing() {
    let (mut dictation, wish, [_, engine]) = persons_first_item();
    let items = vec![
        ProposedItem {
            keep: Some(engine),
            ..item(field("amount", 1), vec![span(0, 2, 5)])
        },
        item(field("notes", 0), vec![span(0, 1, 2)]),
    ];
    let why = PlacementFault::PersonsWords;
    assert_refused_whole(&mut dictation, 400, wish, items, why, "the person's words");
}

// covers: REQ-ATOM-001
#[test]
fn a_last_item_that_keeps_the_persons_item_changes_nothing() {
    let (mut dictation, wish, [persons, engine]) = persons_first_item();
    let items = vec![
        ProposedItem {
            keep: Some(engine),
            ..item(field("amount", 1), vec![span(0, 3, 5)])
        },
        ProposedItem {
            keep: Some(persons),
            ..item(field("notes", 0), vec![span(0, 2, 3)])
        },
    ];
    let why = PlacementFault::PersonsItem;
    assert_refused_whole(
        &mut dictation,
        400,
        wish,
        items,
        why,
        "the person's item kept",
    );
}

// covers: REQ-ATOM-001
#[test]
fn a_last_item_wrong_beside_an_open_question_changes_nothing() {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    });
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    assert_eq!(wishes.len(), 2, "two hearings at once");
    heard(&mut dictation, 100, wishes[0].id, "the left water");
    let step = heard(&mut dictation, 100, wishes[1].id, "the right water");
    assert_eq!(dictation.board().questions.len(), 1);
    let wish = place_wish(&step);
    let items = vec![
        item(field("notes", 0), vec![span(0, 0, 1)]),
        item(field("nowhere", 0), vec![span(0, 1, 3)]),
    ];
    assert_refused_whole(
        &mut dictation,
        200,
        wish,
        items,
        PlacementFault::UnknownField,
        "an open question's words in a field that does not exist",
    );
}

// covers: REQ-ATOM-001
#[test]
fn a_placement_with_one_item_too_many_changes_nothing() {
    let (mut dictation, step) = start_with(|draft| {
        draft.live_words = false;
        draft.limits.items_max = 2;
    });
    assert!(step.failures.is_empty());
    let step = hear(&mut dictation, 0, 0, 0, "the water small dust seen");
    let wish = place_wish(&step);
    let mut items = good_head();
    items.push(item(field("notes", 0), vec![span(0, 3, 5)]));
    assert_refused_whole(
        &mut dictation,
        200,
        wish,
        items,
        PlacementFault::TooMany,
        "three items, two allowed",
    );
}

// covers: REQ-ATOM-001
#[test]
fn a_last_item_that_parts_a_decisive_word_from_the_next_changes_nothing() {
    let mut dictation = start();
    let step = hear(&mut dictation, 0, 0, 0, "no water small dust");
    let wish = place_wish(&step);
    let items = vec![
        item(field("notes", 0), vec![span(0, 2, 3)]),
        item(field("summary", 0), vec![span(0, 3, 4)]),
        item(field("notes", 0), vec![span(0, 0, 1)]),
    ];
    let why = PlacementFault::SplitsDecisive;
    assert_refused_whole(
        &mut dictation,
        200,
        wish,
        items,
        why,
        "\"no\" without \"water\"",
    );
}

const WORDS: [&str; 8] = [
    "the", "left", "water", "small", "dust", "not", "seen", "normal",
];

/// A random place the layout has.
fn random_place(rng: &mut Rng) -> Place {
    match rng.below(5) {
        0 => field("notes", 0),
        1 => field("summary", 0),
        2 => field("name", rng.between(1, 4) as u32),
        3 => field("amount", rng.between(1, 4) as u32),
        _ => Place::NotPlaced,
    }
}

/// Splits the words of part 0 into random items of one or two spans. An item never ends on a
/// decisive word that has a word after it: that word must stay with the next one.
fn random_items(rng: &mut Rng, words: &[&str]) -> Vec<ProposedItem> {
    let count = words.len() as u32;
    let decisive = |word: u32| ["left", "right", "no", "not"].contains(&words[word as usize]);
    let mut items = Vec::new();
    let mut word = 0;
    while word < count {
        let mut end = rng.between(u64::from(word) + 1, u64::from(count)) as u32;
        while end < count && decisive(end - 1) {
            end += 1;
        }
        let spans = if end - word >= 2 && rng.chance(300) {
            let middle = rng.between(u64::from(word) + 1, u64::from(end) - 1) as u32;
            vec![span(0, word, middle), span(0, middle, end)]
        } else {
            vec![span(0, word, end)]
        };
        items.push(item(random_place(rng), spans));
        word = end;
    }
    items
}

/// Makes one item of a good proposal wrong in one random way; returns what was done.
fn spoil(rng: &mut Rng, items: &mut [ProposedItem], count: u32) -> &'static str {
    let index = rng.below(items.len() as u64) as usize;
    let other = (index + 1) % items.len();
    let other_span = items[other].spans[0];
    let several = items.len() > 1;
    let target = &mut items[index];
    match rng.below(9) {
        0 => {
            target.place = field("nowhere", 0);
            "unknown field"
        }
        1 => {
            target.place = field("rows", 1);
            "a group"
        }
        2 => {
            target.place = field("summary", 3);
            "a row in a plain field"
        }
        3 => {
            target.place = field("amount", 0);
            "no row in a repeating field"
        }
        4 if several => {
            target.spans.push(other_span);
            "a word of another item"
        }
        5 => {
            target.spans[0].words.end = count + 1 + rng.below(5) as u32;
            "out of range"
        }
        6 => {
            target.spans[0].words.end = target.spans[0].words.start;
            "an empty span"
        }
        7 => {
            target.spans[0].source = Source::Part(PartNo(3));
            "a part never heard"
        }
        _ => {
            target.keep = Some(ItemId(1_000 + rng.below(100)));
            "an unknown item kept"
        }
    }
}

// covers: REQ-ATOM-001
#[test]
fn seeded_placements_spoiled_in_one_item_change_nothing() {
    for seed in 0..400_u64 {
        let mut rng = Rng::new(seed);
        let count = rng.between(1, 8) as u32;
        let words: Vec<&str> = (0..count).map(|_| *rng.pick(&WORDS)).collect();
        let text = words.join(" ");
        let mut items = random_items(&mut rng, &words);
        let good = items.clone();
        let what = spoil(&mut rng, &mut items, count);
        let label = format!("seed {seed}: {what}");

        let mut dictation = start();
        let step = hear(&mut dictation, 0, 0, 0, &text);
        let wish = place_wish(&step);
        let before = snapshot(&dictation);
        let step = placed(&mut dictation, 200, wish, items);
        assert!(step.events.is_empty(), "{label}: an event");
        assert!(
            matches!(step.failures.as_slice(), [Failure::PlacementRefused { .. }]),
            "{label}: {:?}",
            step.failures
        );
        assert_unchanged(&dictation, &before, &label);

        let mut dictation = start();
        let step = hear(&mut dictation, 0, 0, 0, &text);
        let wish = place_wish(&step);
        let item_count = good.len();
        let step = placed(&mut dictation, 200, wish, good);
        assert!(step.failures.is_empty(), "{label}: the good one fails");
        assert_eq!(step.events.len(), 1, "{label}: one event");
        assert_eq!(dictation.board().items.len(), item_count, "{label}: items");
        let tally = dictation.tally().unwrap();
        assert_eq!(
            tally.in_fields + tally.shown_not_placed,
            u64::from(count),
            "{label}: every word in an item"
        );
    }
}

/// The kinds of events, by tag.
fn tags(step: &Step) -> Vec<u8> {
    step.events.iter().map(|event| event.kind.tag()).collect()
}

const PHRASE: u8 = 3;
const ASKED: u8 = 14;

/// A dictation that hears every part twice.
fn twice() -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
        draft.placement = false;
    })
    .0
}

// covers: REQ-ATOM-002
#[test]
fn a_phrase_and_its_question_come_in_the_same_step() {
    for first_answer in 0..2 {
        let mut dictation = twice();
        let steps = speak(&mut dictation, 0, 0, 0, SECOND);
        let wishes = hear_wishes(&steps);
        assert_eq!(wishes.len(), 2);
        let texts = ["no water on the left", "no water on the right"];
        let step = heard(
            &mut dictation,
            100,
            wishes[first_answer].id,
            texts[first_answer],
        );
        assert!(step.events.is_empty(), "nothing before both hearings came");
        assert!(
            dictation
                .board()
                .sources
                .get(Source::Part(PartNo(0)))
                .is_none()
        );
        let other = 1 - first_answer;
        let step = heard(&mut dictation, 200, wishes[other].id, texts[other]);
        assert_eq!(
            tags(&step),
            vec![PHRASE, ASKED],
            "phrase and question together"
        );
        let EventKind::Asked(question) = &step.events[1].kind else {
            panic!("a question");
        };
        assert_eq!(question.part, PartNo(0));
        assert_eq!(question.words, WordRange { start: 4, end: 5 });
        assert_eq!(dictation.board().questions.len(), 1);
        assert!(
            dictation
                .board()
                .sources
                .get(Source::Part(PartNo(0)))
                .is_some()
        );
    }
}

// covers: REQ-ATOM-002
#[test]
fn every_question_of_a_phrase_comes_in_its_step() {
    let mut dictation = twice();
    let steps = speak(&mut dictation, 0, 0, 0, SECOND);
    let wishes = hear_wishes(&steps);
    heard(
        &mut dictation,
        100,
        wishes[0].id,
        "left side no water not seen",
    );
    let step = heard(&mut dictation, 100, wishes[1].id, "right side water seen");
    let asked = tags(&step).iter().filter(|tag| **tag == ASKED).count();
    assert!(asked >= 2, "several questions: {:?}", tags(&step));
    assert_eq!(tags(&step)[0], PHRASE);
    assert!(tags(&step)[1..].iter().all(|tag| *tag == ASKED));
    assert_eq!(dictation.board().questions.len(), asked);
}

// covers: REQ-ATOM-002
#[test]
fn a_question_waits_with_its_phrase_for_the_parts_before_it() {
    let mut dictation = twice();
    let first = hear_wishes(&speak(&mut dictation, 0, 0, 0, SECOND));
    let second = hear_wishes(&speak(&mut dictation, 0, 1, 20_000, SECOND));
    assert_eq!((first.len(), second.len()), (2, 2));
    let step = heard(&mut dictation, 100, second[0].id, "the left dust");
    assert!(step.events.is_empty());
    let step = heard(&mut dictation, 100, second[1].id, "the right dust");
    assert!(step.events.is_empty(), "part 1 waits for part 0");
    assert!(
        dictation.board().questions.is_empty(),
        "no question before its phrase"
    );
    heard(&mut dictation, 200, first[0].id, "normal");
    let step = heard(&mut dictation, 200, first[1].id, "normal");
    assert_eq!(tags(&step), vec![PHRASE, PHRASE, ASKED]);
    let EventKind::Asked(question) = &step.events[2].kind else {
        panic!("a question");
    };
    assert_eq!(question.part, PartNo(1));
}

// covers: REQ-ATOM-002
#[test]
fn rebuilding_after_any_step_never_holds_a_phrase_without_its_questions() {
    let mut dictation = twice();
    let first = hear_wishes(&speak(&mut dictation, 0, 0, 0, SECOND));
    let second = hear_wishes(&speak(&mut dictation, 0, 1, 20_000, SECOND));
    let answers = [
        (second[1].id, "right no dust"),
        (first[0].id, "left water"),
        (second[0].id, "left dust"),
        (first[1].id, "right water"),
    ];
    for (index, (wish, text)) in answers.into_iter().enumerate() {
        heard(&mut dictation, 100 + index as u64, wish, text);
        let rebuilt = Durable::replay(dictation.events()).unwrap();
        let phrased: Vec<PartNo> = rebuilt.phrases.clone();
        for part in phrased {
            let expected = usize::from(part == PartNo(0) || part == PartNo(1));
            let questions = rebuilt.board.questions.values().filter(|q| q.part == part);
            assert!(
                questions.count() >= expected,
                "part {part:?} lost its question"
            );
        }
    }
    assert_eq!(dictation.durable().phrases.len(), 2);
}

/// A finished dictation with a phrase, a placement and a question.
fn journal() -> Vec<Event> {
    let (mut dictation, _) = start_with(|draft| {
        draft.live_words = false;
        draft.second_hearing = true;
    });
    let wishes = hear_wishes(&speak(&mut dictation, 0, 0, 0, SECOND));
    heard(&mut dictation, 100, wishes[0].id, "the left water");
    let step = heard(&mut dictation, 100, wishes[1].id, "the right water");
    let wish = place_wish(&step);
    let proposal = place_everything(dictation.board());
    dictation.step(
        TimeMs(200),
        &Command::Result {
            wish,
            answer: WishAnswer::Placed(proposal),
        },
    );
    let stop = Command::Stop {
        next_part: PartNo(1),
    };
    let step = dictation.step(TimeMs(300), &stop);
    assert_eq!(step.answer, Answer::Taken);
    assert!(dictation.is_finished(), "the journal's dictation finished");
    dictation.events().to_vec()
}

/// Numbers events again from 1.
fn renumber(mut events: Vec<Event>) -> Vec<Event> {
    for (index, event) in events.iter_mut().enumerate() {
        event.seq = Seq(index as u64 + 1);
    }
    events
}

fn index_of(events: &[Event], tag: u8) -> usize {
    events
        .iter()
        .position(|event| event.kind.tag() == tag)
        .unwrap()
}

/// Journals that each break one rule, with the rule.
fn broken_journals() -> Vec<(Vec<Event>, &'static str)> {
    let good = journal();
    let finished = good.len() - 1;
    let open = good[..finished].to_vec();
    let mut list = Vec::new();

    let mut hole = open.clone();
    hole.remove(2);
    list.push((hole, "events-without-holes"));

    let mut swapped = open.clone();
    swapped.swap(1, 2);
    list.push((swapped, "events-without-holes"));

    let mut wrong_part = open.clone();
    let at = index_of(&wrong_part, PHRASE);
    if let EventKind::Phrase(phrase) = &mut wrong_part[at].kind {
        phrase.part = PartNo(1);
    }
    list.push((wrong_part, "commit-in-spoken-order"));

    let mut twice = open.clone();
    twice.insert(at + 1, open[at].clone());
    list.push((renumber(twice), "commit-in-spoken-order"));

    list.push((renumber(open[1..].to_vec()), "started-first"));

    let mut after_end = good.clone();
    after_end.push(Event {
        seq: Seq(0),
        at: TimeMs(400),
        kind: EventKind::Paused,
    });
    list.push((renumber(after_end), "nothing-after-finished"));

    let mut placement = open.clone();
    let at = index_of(&placement, 13);
    if let EventKind::Placed(changes) = &mut placement[at].kind {
        changes.revision = Revision(5);
    }
    list.push((placement, "placements-in-order"));

    let mut answer = open.clone();
    answer.push(Event {
        seq: Seq(0),
        at: TimeMs(400),
        kind: EventKind::Answered {
            question: QuestionId(9),
            reply: Reply::Dismiss,
        },
    });
    list.push((renumber(answer), "answer-an-open-question"));

    let mut undo = open.clone();
    undo.push(Event {
        seq: Seq(0),
        at: TimeMs(400),
        kind: EventKind::Undone {
            part: PartNo(4),
            kept: Vec::new(),
        },
    });
    list.push((renumber(undo), "undo-a-phrase"));

    let mut epoch = open.clone();
    epoch.push(Event {
        seq: Seq(0),
        at: TimeMs(400),
        kind: EventKind::Rebuilt { epoch: Epoch(0) },
    });
    list.push((renumber(epoch), "epochs-grow"));

    list
}

// covers: REQ-ATOM-003
#[test]
fn a_journal_that_breaks_a_rule_is_refused_by_replay_and_rebuild() {
    let good = journal();
    assert!(Durable::replay(&good).is_ok());
    for (events, rule) in broken_journals() {
        assert_eq!(
            Durable::replay(&events).err(),
            Some(InternalFault { rule }),
            "replay of a journal breaking {rule}"
        );
        let rebuilt = Dictation::rebuild(events, TimeMs(1_000));
        assert_eq!(
            rebuilt.err(),
            Some(InternalFault { rule }),
            "rebuild of a journal breaking {rule}"
        );
    }
    assert_eq!(
        Durable::replay(&[]),
        Ok(Durable::default()),
        "nothing replays to nothing"
    );
    let nothing = Dictation::rebuild(Vec::new(), TimeMs(0)).err();
    assert_eq!(
        nothing,
        Some(InternalFault {
            rule: "started-first"
        }),
        "no dictation"
    );
}

/// A journal whose last placement puts a word in a second item: order is right, accounting is
/// broken, so rebuild refuses it.
fn journal_with_a_word_twice() -> Vec<Event> {
    let mut dictation = start();
    let step = hear(&mut dictation, 0, 0, 0, "the left water");
    let wish = place_wish(&step);
    placed(
        &mut dictation,
        100,
        wish,
        vec![item(field("notes", 0), vec![span(0, 0, 3)])],
    );
    let mut events = dictation.events().to_vec();
    let twice = Item {
        id: ItemId(50),
        owner: Owner::Engine,
        place: field("summary", 0),
        certainty: Certainty::Certain,
        spans: vec![span(0, 1, 2)],
        text: Spoken::new("left".to_owned()),
        forms: Vec::new(),
        disputes: Vec::new(),
    };
    events.push(Event {
        seq: Seq(0),
        at: TimeMs(150),
        kind: EventKind::Placed(Placement {
            revision: Revision(2),
            changes: vec![Change::Added(twice)],
        }),
    });
    renumber(events)
}

/// Every kind of command, for a broken dictation to answer.
fn every_command() -> Vec<Command> {
    let frame = frames(1, 20_000, FRAME).remove(0);
    let wish = WishId {
        epoch: Epoch(1),
        number: 1,
    };
    vec![
        Command::Sound(frame),
        Command::Cut {
            part: PartNo(1),
            part_start: SampleOffset(20_000),
            length: Samples(1),
            voiced: true,
        },
        Command::Discard { part: PartNo(1) },
        Command::Pause,
        Command::Unpause,
        Command::Language {
            code: "bn".to_owned(),
        },
        Command::Focus(Focus {
            field: Some(FieldId("summary".to_owned())),
            row: 0,
            only: false,
        }),
        Command::Undo { part: None },
        Command::Answer {
            question: QuestionId(0),
            reply: Reply::Dismiss,
        },
        Command::Edited {
            items: vec![ItemId(0)],
        },
        Command::Stop {
            next_part: PartNo(2),
        },
        Command::Tick,
        Command::Result {
            wish,
            answer: WishAnswer::Failed(WishFailed::Error),
        },
    ]
}

// covers: REQ-ATOM-003
#[test]
fn a_journal_that_breaks_word_accounting_is_refused_by_rebuild() {
    let twice = journal_with_a_word_twice();
    let mut wrong_text = twice.clone();
    let last = wrong_text.len() - 1;
    if let EventKind::Placed(placement) = &mut wrong_text[last].kind {
        if let Change::Added(item) = &mut placement.changes[0] {
            item.spans = vec![span(0, 2, 3)];
            item.text = Spoken::new("right".to_owned());
        }
    }
    for (events, rule) in [
        (twice, "word-counted-once"),
        (wrong_text, "item-text-from-spans"),
    ] {
        let rebuilt = Dictation::rebuild(events, TimeMs(1_000));
        assert_eq!(
            rebuilt.err(),
            Some(InternalFault { rule }),
            "a journal breaking {rule}"
        );
    }
}

/// A dictation brought to the moment before one kind of step, and the command of that step.
fn before_the_step(kind: usize) -> (Dictation, Command) {
    let mut dictation = start();
    let all = frames(0, 0, SECOND);
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(SECOND as u64),
        voiced: true,
    };
    if kind == 0 {
        return (dictation, Command::Sound(all[0].clone()));
    }
    for frame in all {
        dictation.step(TimeMs(0), &Command::Sound(frame));
    }
    if kind == 1 {
        return (dictation, cut);
    }
    let step = dictation.step(TimeMs(0), &cut);
    let wish = hear_wishes(std::slice::from_ref(&step))[0].id;
    let text = Spoken::new("the left water".to_owned());
    let heard_answer = Command::Result {
        wish,
        answer: WishAnswer::Heard {
            text,
            confidence: None,
            provisional: false,
        },
    };
    if kind == 2 {
        return (dictation, heard_answer);
    }
    let step = dictation.step(TimeMs(100), &heard_answer);
    let wish = place_wish(&step);
    let answer = WishAnswer::Placed(place_everything(dictation.board()));
    let placement = Command::Result { wish, answer };
    if kind == 3 {
        return (dictation, placement);
    }
    dictation.step(TimeMs(200), &placement);
    let first = dictation.board().items.iter().next().unwrap().id;
    let edit = Command::Edited { items: vec![first] };
    if kind == 4 {
        return (dictation, edit);
    }
    let step = dictation.step(TimeMs(300), &edit);
    assert_eq!(step.answer, Answer::Taken);
    (
        dictation,
        Command::Stop {
            next_part: PartNo(1),
        },
    )
}

// covers: REQ-ATOM-003
#[test]
fn a_rule_broken_inside_a_step_commits_nothing_and_every_later_command_answers_the_fault() {
    let names = [
        "a frame",
        "a cut",
        "a hearing",
        "a placement",
        "an edit",
        "a stop",
    ];
    for (kind, name) in names.iter().enumerate() {
        let (mut dictation, command) = before_the_step(kind);
        let events = dictation.events().to_vec();
        let durable = dictation.durable().clone();
        let board = dictation.board().clone();
        let bytes = dictation.encoded().bytes().to_vec();
        dictation.arm_fault_for_tests("armed-for-tests");
        let fault = InternalFault {
            rule: "armed-for-tests",
        };
        let step = dictation.step(TimeMs(1_000), &command);
        assert_eq!(step.answer, Answer::Fault(fault), "{name}");
        assert!(step.events.is_empty(), "{name}: the step's events are kept");
        assert!(step.wishes.is_empty(), "{name}: the step's wishes are kept");
        assert_eq!(dictation.fault(), Some(fault), "{name}");
        assert!(
            dictation.events() == events.as_slice(),
            "{name}: events changed"
        );
        assert!(dictation.board() == &board, "{name}: the board changed");
        assert!(dictation.durable() == &durable, "{name}: the state changed");
        assert!(
            dictation.encoded().bytes() == bytes.as_slice(),
            "{name}: bytes"
        );
        let mut later = every_command();
        later.push(command);
        for (index, command) in later.iter().enumerate() {
            for _ in 0..2 {
                let step = dictation.step(TimeMs(2_000 + index as u64 * 1_000), command);
                assert_eq!(step, Step::new(Answer::Fault(fault)), "{name}: {command:?}");
            }
        }
        assert!(
            dictation.events() == events.as_slice(),
            "{name}: later events"
        );
        assert!(dictation.durable() == &durable, "{name}: later state");
    }
}

// covers: REQ-ATOM-003
#[test]
fn an_armed_fault_spares_the_steps_before_it() {
    let (mut dictation, command) = before_the_step(2);
    dictation.arm_fault_for_tests("armed-for-tests");
    let rebuilt = Dictation::rebuild(dictation.events().to_vec(), TimeMs(500)).unwrap();
    assert_eq!(
        rebuilt.0.fault(),
        None,
        "the journal before the fault is good"
    );
    let step = dictation.step(TimeMs(1_000), &command);
    assert!(matches!(step.answer, Answer::Fault(_)));
    let events = dictation.events().to_vec();
    let (rebuilt, step) = Dictation::rebuild(events, TimeMs(2_000)).unwrap();
    assert_eq!(step.answer, Answer::Taken, "the last good state rebuilds");
    assert_eq!(rebuilt.fault(), None);
}

// Deliberate break: in crates/shruti-core/src/placement/validate.rs, let `validate` stop at the
// first item with a wrong field and keep the items before it, instead of refusing the whole:
//   sed -i 's/check_place(&proposed.place, context.layout)?;/if check_place(\&proposed.place,
//   context.layout).is_err() { break; }/' crates/shruti-core/src/placement/validate.rs
// (one line). Verified: `a_placement_right_but_for_its_last_item_changes_nothing` fails with
// "unknown field: no event: [... Placed ...]", and the middle-item and seeded tests fail too.
