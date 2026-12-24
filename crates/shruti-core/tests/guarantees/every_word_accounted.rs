//! Guarantee 7, Every word is accounted for: each heard word is in a field, not placed, in an
//! open question, the person's, withdrawn or replaced. This file attacks it with placements that
//! drop, double, overlap and swap words, with undo, edit, answer and placement in every order,
//! and with seeded random placements, recounting every word by itself after every step.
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

#[path = "../support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// Samples in every part: two seconds, room for sixteen words.
const LENGTH: usize = 32_000;

/// A dictation, its clock, the checks of every step, and the placement wish awaited.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    place: Option<PlaceWish>,
    known: BTreeSet<Source>,
}

impl Run {
    fn new(label: &str, change: impl FnOnce(&mut SettingsDraft)) -> Run {
        let (dictation, step) = start_with(|draft| {
            draft.live_words = false;
            change(draft);
        });
        let mut observer = Observer::new(label.to_owned());
        observer.see(&dictation, &step, true);
        Run {
            dictation,
            now: 0,
            observer,
            place: None,
            known: BTreeSet::new(),
        }
    }

    /// One command, checked by the observer and recounted word by word.
    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        recount(&self.dictation, &self.observer.label);
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
            self.place = Some(wish);
            self.known = self
                .dictation
                .board()
                .sources
                .iter()
                .map(|(s, _)| *s)
                .collect();
        }
        step
    }

    /// Sends a whole part and its cut; returns the hearing wishes.
    fn speak(&mut self, part: u32) -> Vec<HearWish> {
        let start = u64::from(part) * 100_000;
        let mut steps = Vec::new();
        for frame in frames(part, start, LENGTH) {
            steps.push(self.step(&Command::Sound(frame)));
        }
        steps.push(self.step(&Command::Cut {
            part: PartNo(part),
            part_start: SampleOffset(start),
            length: Samples(LENGTH as u64),
            voiced: true,
        }));
        hear_wishes(&steps)
    }

    fn hear(&mut self, wish: WishId, text: &str) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }

    /// A part heard once.
    fn say(&mut self, part: u32, text: &str) -> Step {
        let wishes = self.speak(part);
        self.hear(wishes[0].id, text)
    }

    /// A part heard twice, with second hearing on.
    fn say_twice(&mut self, part: u32, first: &str, second: &str) -> Step {
        let wishes = self.speak(part);
        assert_eq!(wishes.len(), 2, "both recognisers are asked at once");
        self.hear(wishes[0].id, first);
        self.hear(wishes[1].id, second)
    }

    /// Answers the awaited placement wish.
    fn place(&mut self, proposal: Proposal) -> Step {
        let wish = self.place.take().expect("a placement is awaited");
        let answer = WishAnswer::Placed(proposal);
        self.step(&Command::Result {
            wish: wish.id,
            answer,
        })
    }

    fn place_all(&mut self) -> Step {
        let proposal = place_everything(self.dictation.board());
        self.place(proposal)
    }

    fn tally(&self) -> Tally {
        self.dictation.tally().expect("the words can be counted")
    }
}

fn span(part: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(part)),
        words: WordRange { start, end },
    }
}

fn notes(spans: Vec<Span>) -> ProposedItem {
    ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId("notes".to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans,
    }
}

fn refusal(step: &Step) -> Option<PlacementFault> {
    step.failures.iter().find_map(|failure| {
        if let Failure::PlacementRefused { why } = failure {
            Some(*why)
        } else {
            None
        }
    })
}

fn not_covered(step: &Step) -> Option<u32> {
    step.failures.iter().find_map(|failure| {
        if let Failure::WordsNotCovered { count } = failure {
            Some(*count)
        } else {
            None
        }
    })
}

fn left_not_placed(step: &Step) -> Option<PlacementFault> {
    step.events.iter().find_map(|event| {
        if let EventKind::LeftNotPlaced { why } = event.kind {
            Some(why)
        } else {
            None
        }
    })
}

fn placed(step: &Step) -> bool {
    step.events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Placed(_)))
}

/// Counts every word without the core's tally: each word must be held at most once, by words
/// that exist, and the counts must equal the core's.
fn recount(dictation: &Dictation, label: &str) {
    let board = dictation.board();
    let mut held: BTreeMap<(Source, u32), &'static str> = BTreeMap::new();
    for item in board.items.iter() {
        let kind = match (item.owner, &item.place) {
            (Owner::Person, _) => "person",
            (Owner::Engine, Place::NotPlaced) => "shown",
            (Owner::Engine, Place::Field { .. }) => "field",
            (Owner::Engine, Place::Instruction) => "instruction",
        };
        for span in &item.spans {
            for word in span.words.start..span.words.end {
                let text = board.sources.get(span.source);
                assert!(
                    text.is_some_and(|text| word < text.len()),
                    "{label}: an item holds a word that was never heard"
                );
                if item.owner == Owner::Engine {
                    assert_eq!(
                        text.and_then(|text| text.state(word)),
                        Some(WordState::Live),
                        "{label}: the engine holds a word that is gone"
                    );
                }
                let before = held.insert((span.source, word), kind);
                assert!(before.is_none(), "{label}: a word is held twice");
            }
        }
    }
    for question in board.questions.values() {
        for word in question.words.start..question.words.end {
            // A disputed word may stand in one of the engine's items as heard; it is counted
            // once, in its question (REQ-DOUBT-007). The person's words are never asked about.
            let before = held.insert((Source::Part(question.part), word), "question");
            assert!(
                matches!(before, None | Some("field" | "shown" | "instruction")),
                "{label}: a word is held twice"
            );
        }
    }
    let mut counted = Tally::default();
    let mut words = 0;
    for (source, text) in board.sources.iter() {
        for word in 0..text.len() {
            words += 1;
            let counter = match (held.get(&(*source, word)), text.persons, text.state(word)) {
                (Some(&"person"), _, _) | (None, true, _) => &mut counted.persons,
                (Some(&"shown"), _, _) => &mut counted.shown_not_placed,
                (Some(&"field"), _, _) => &mut counted.in_fields,
                (Some(&"instruction"), _, _) => &mut counted.instructions,
                (Some(_), _, _) => &mut counted.in_questions,
                (None, false, Some(WordState::Withdrawn)) => &mut counted.withdrawn,
                (None, false, Some(WordState::Replaced)) => &mut counted.replaced,
                (None, false, _) => &mut counted.not_placed,
            };
            *counter += 1;
        }
    }
    let tally = dictation
        .tally()
        .unwrap_or_else(|fault| panic!("{label}: {fault:?}"));
    assert_eq!(tally, counted, "{label}: the core counts words elsewhere");
    assert_eq!(tally.total(), words, "{label}: a word is not accounted for");
}

/// Live words of the known sources that no item or question holds, counted by the test.
fn uncovered(board: &Board, known: &BTreeSet<Source>) -> u32 {
    let (persons, asked) = held_words(board);
    let placed: BTreeSet<(Source, u32)> = board
        .items
        .iter()
        .flat_map(|item| item.spans.iter())
        .flat_map(|span| (span.words.start..span.words.end).map(|word| (span.source, word)))
        .collect();
    let mut count = 0;
    for source in known {
        let Some(text) = board.sources.get(*source) else {
            continue;
        };
        if text.persons {
            continue;
        }
        for word in 0..text.len() {
            let key = (*source, word);
            let free = text.state(word) == Some(WordState::Live)
                && !placed.contains(&key)
                && !persons.contains(&key)
                && !asked.contains(&key);
            count += u32::from(free);
        }
    }
    count
}

// covers: REQ-ACC-001
#[test]
fn a_full_placement_puts_every_word_in_a_field() {
    let mut run = Run::new("full placement", |_| {});
    run.say(0, "the left door is fine");
    assert_eq!(
        run.tally().not_placed,
        5,
        "words wait as not placed before a placement"
    );
    let step = run.place_all();
    assert!(placed(&step));
    assert_eq!(not_covered(&step), None);
    let tally = run.tally();
    assert_eq!(tally.in_fields, 5);
    assert_eq!(tally.total(), 5);
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_drops_words_is_taken_and_reports_their_exact_number() {
    let mut run = Run::new("drop", |_| {});
    run.say(0, "one two three four five");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 1, 3)])],
    });
    assert_eq!(step.answer, Answer::Taken);
    assert!(placed(&step), "a placement that drops words is still taken");
    assert_eq!(not_covered(&step), Some(3));
    let tally = run.tally();
    assert_eq!((tally.in_fields, tally.not_placed), (2, 3));
}

// covers: REQ-ACC-002
#[test]
fn every_count_of_dropped_words_is_reported_exactly() {
    for kept in 0..=6_u32 {
        let mut run = Run::new("drop count", |_| {});
        run.say(0, "a b c d e f");
        let items = if kept == 0 {
            vec![]
        } else {
            vec![notes(vec![span(0, 0, kept)])]
        };
        let step = run.place(Proposal {
            forms: Vec::new(),
            items,
        });
        let dropped = 6 - kept;
        let expected = if dropped == 0 { None } else { Some(dropped) };
        assert_eq!(not_covered(&step), expected, "kept {kept}");
        assert_eq!(run.tally().not_placed, u64::from(dropped));
    }
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_forgets_a_whole_phrase_reports_all_its_words() {
    let mut run = Run::new("forget phrase", |_| {});
    run.say(0, "first phrase here");
    run.place_all();
    run.say(1, "second phrase of five words");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)])],
    });
    assert_eq!(not_covered(&step), Some(5));
    assert_eq!(run.tally().not_placed, 5);
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_drops_an_items_words_puts_them_back_to_not_placed() {
    let mut run = Run::new("shrink", |_| {});
    run.say(0, "a b c d");
    run.place_all();
    assert_eq!(run.tally().in_fields, 4);
    run.say(1, "e f");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 1)]), notes(vec![span(1, 0, 2)])],
    });
    assert_eq!(not_covered(&step), Some(3));
    assert_eq!((run.tally().in_fields, run.tally().not_placed), (3, 3));
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_doubles_a_word_in_one_item_is_refused_and_changes_nothing() {
    let mut run = Run::new("double in item", |_| {});
    run.say(0, "left door rust");
    run.place_all();
    let before = run.dictation.board().clone();
    run.say(1, "more words");
    let board_before = run.dictation.board().clone();
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(vec![span(0, 0, 2), span(0, 1, 3)]),
            notes(vec![span(1, 0, 2)]),
        ],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::WordTwice));
    assert!(!placed(&step));
    assert_eq!(run.dictation.board(), &board_before);
    assert_eq!(run.dictation.board().items, before.items);
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_overlaps_words_of_two_items_is_refused() {
    let mut run = Run::new("overlap", |_| {});
    run.say(0, "a b c d e");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)]), notes(vec![span(0, 2, 5)])],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::WordTwice));
    assert!(!placed(&step));
    assert_eq!(run.tally().not_placed, 5);
    assert_eq!(
        not_covered(&step),
        None,
        "a refused placement reports no uncovered words"
    );
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_repeats_the_same_span_or_the_same_item_is_refused() {
    let mut run = Run::new("repeat", |_| {});
    run.say(0, "a b c");
    let twice = notes(vec![span(0, 0, 3)]);
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![twice.clone(), twice],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::WordTwice));
    run.say(1, "d");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(vec![span(0, 0, 3), span(0, 0, 3)]),
            notes(vec![span(1, 0, 1)]),
        ],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::WordTwice));
    assert_eq!(run.tally().not_placed, 4);
}

// covers: REQ-ACC-002
#[test]
fn a_placement_that_doubles_a_word_in_its_last_item_only_is_refused_as_a_whole() {
    let mut run = Run::new("last item", |_| {});
    run.say(0, "a b c d e f g h");
    let mut items: Vec<ProposedItem> = (0..8).map(|w| notes(vec![span(0, w, w + 1)])).collect();
    items.push(notes(vec![span(0, 7, 8)]));
    let step = run.place(Proposal {
        forms: Vec::new(),
        items,
    });
    assert_eq!(refusal(&step), Some(PlacementFault::WordTwice));
    assert!(run.dictation.board().items.is_empty());
}

// covers: REQ-ACC-001
#[test]
fn a_placement_that_swaps_words_keeps_each_word_once() {
    let mut run = Run::new("swap", |_| {});
    run.say(0, "one two three");
    run.say(1, "four five");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(vec![span(1, 1, 2), span(0, 2, 3), span(0, 0, 1)]),
            notes(vec![span(1, 0, 1), span(0, 1, 2)]),
        ],
    });
    assert!(placed(&step));
    let texts: Vec<&str> = run
        .dictation
        .board()
        .items
        .iter()
        .map(|i| i.text.as_str())
        .collect();
    assert_eq!(texts, ["five three one", "four two"]);
    assert_eq!(run.tally().in_fields, 5);
    // swapping the two items again, keeping their ids
    let ids: Vec<ItemId> = run.dictation.board().items.iter().map(|i| i.id).collect();
    run.say(2, "six");
    let mut first = notes(vec![span(1, 0, 1), span(0, 1, 2), span(2, 0, 1)]);
    first.keep = Some(ids[0]);
    let mut second = notes(vec![span(1, 1, 2), span(0, 2, 3), span(0, 0, 1)]);
    second.keep = Some(ids[1]);
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![first, second],
    });
    assert!(placed(&step));
    assert_eq!(run.tally().in_fields, 6);
}

// covers: REQ-ACC-002
#[test]
fn an_empty_placement_returns_every_engine_word_to_not_placed() {
    let mut run = Run::new("empty", |_| {});
    run.say(0, "a b c");
    run.place_all();
    run.say(1, "d e");
    let step = run.place(Proposal::default());
    assert_eq!(not_covered(&step), Some(5));
    let tally = run.tally();
    assert_eq!((tally.in_fields, tally.not_placed), (0, 5));
}

// covers: REQ-ACC-001, REQ-ACC-002
#[test]
fn words_heard_after_the_placement_was_asked_are_not_counted_as_dropped() {
    let mut run = Run::new("known", |_| {});
    run.say(0, "a b c");
    run.say(1, "d e");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)])],
    });
    assert_eq!(not_covered(&step), None, "part 1 came after the wish");
    assert_eq!(
        run.tally().not_placed,
        2,
        "its words still wait as not placed"
    );
    assert!(run.place.is_some(), "and a new placement is asked for them");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)])],
    });
    assert_eq!(not_covered(&step), Some(2));
}

// covers: REQ-HALT-004, REQ-ACC-001
#[test]
fn after_two_refusals_in_a_row_the_core_shows_the_left_out_words_itself() {
    let mut run = Run::new("left not placed", |_| {});
    run.say(0, "a b c");
    let doubled = Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 2)]), notes(vec![span(0, 1, 3)])],
    };
    let first = run.place(doubled.clone());
    assert_eq!(refusal(&first), Some(PlacementFault::WordTwice));
    assert_eq!(
        left_not_placed(&first),
        None,
        "the first refusal is asked again"
    );
    let retry = run.place.clone().expect("asked once more");
    assert_eq!(retry.refused, Some(PlacementFault::WordTwice));
    let second = run.place(doubled);
    assert_eq!(refusal(&second), Some(PlacementFault::WordTwice));
    let kinds: Vec<u8> = second.events.iter().map(|event| event.kind.tag()).collect();
    assert_eq!(kinds, [13, 18], "a placement event, then the reason");
    assert_eq!(left_not_placed(&second), Some(PlacementFault::WordTwice));
    assert_eq!(
        run.dictation.durable().left_not_placed,
        Some(PlacementFault::WordTwice)
    );
    let items: Vec<Item> = run.dictation.board().items.iter().cloned().collect();
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].owner, &items[0].place),
        (Owner::Engine, &Place::NotPlaced)
    );
    assert_eq!(items[0].text.as_str(), "a b c");
    let tally = run.tally();
    assert_eq!((tally.shown_not_placed, tally.not_placed), (3, 0));
    // A later good placement replaces the core's items.
    run.say(1, "d e");
    let step = run.place_all();
    assert_eq!(refusal(&step), None);
    assert!(placed(&step));
    assert!(
        run.dictation.board().items.get(items[0].id).is_none(),
        "replaced"
    );
    let tally = run.tally();
    assert_eq!(
        (tally.in_fields, tally.shown_not_placed, tally.not_placed),
        (5, 0, 0)
    );
}

// covers: REQ-ACC-001
#[test]
fn not_placed_items_are_counted_apart_from_fields() {
    let mut run = Run::new("shown", |_| {});
    run.say(0, "a b c d");
    let mut shown = notes(vec![span(0, 2, 4)]);
    shown.place = Place::NotPlaced;
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 2)]), shown],
    });
    let tally = run.tally();
    assert_eq!(
        (tally.in_fields, tally.shown_not_placed, tally.not_placed),
        (2, 2, 0)
    );
}

// covers: REQ-ACC-003
#[test]
fn undo_withdraws_its_words_and_returns_other_phrases_words_to_not_placed() {
    let mut run = Run::new("undo across", |_| {});
    run.say(0, "a b c");
    run.place_all();
    run.say(1, "d e");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3), span(1, 0, 2)])],
    });
    assert_eq!(run.tally().in_fields, 5);
    let step = run.step(&Command::Undo {
        part: Some(PartNo(1)),
    });
    assert_eq!(step.answer, Answer::Taken);
    let tally = run.tally();
    assert!(
        run.dictation.board().items.is_empty(),
        "the item built from part 1 is gone"
    );
    assert_eq!(
        (tally.withdrawn, tally.not_placed, tally.in_fields),
        (2, 3, 0)
    );
    let step = run.place_all();
    assert!(placed(&step));
    assert_eq!((run.tally().in_fields, run.tally().withdrawn), (3, 2));
}

// covers: REQ-ACC-003
#[test]
fn undo_of_the_last_phrase_leaves_items_of_other_phrases_alone() {
    let mut run = Run::new("undo last", |_| {});
    run.say(0, "a b c");
    run.place_all();
    run.say(1, "d e");
    run.place_all();
    let first = run.dictation.board().items.iter().next().cloned().unwrap();
    run.step(&Command::Undo { part: None });
    assert_eq!(run.dictation.board().items.get(first.id), Some(&first));
    let tally = run.tally();
    assert_eq!(
        (tally.in_fields, tally.withdrawn, tally.not_placed),
        (3, 2, 0)
    );
    let again = run.step(&Command::Undo {
        part: Some(PartNo(1)),
    });
    assert_eq!(again.answer, Answer::AlreadyHad);
}

// covers: REQ-ACC-003, REQ-ACC-001
#[test]
fn undo_closes_the_phrases_questions_and_withdraws_their_words() {
    let mut run = Run::new("undo question", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    assert_eq!(run.tally().in_questions, 1);
    run.step(&Command::Undo { part: None });
    let tally = run.tally();
    assert_eq!((tally.in_questions, tally.withdrawn), (0, 3));
    assert!(run.dictation.board().questions.is_empty());
}

// covers: REQ-ACC-001, REQ-ACC-003
#[test]
fn undo_of_a_phrase_the_person_holds_leaves_the_words_with_the_person() {
    let mut run = Run::new("undo person", |_| {});
    run.say(0, "a b c");
    run.place_all();
    let id = run.dictation.board().items.iter().next().unwrap().id;
    run.step(&Command::Edited { items: vec![id] });
    run.step(&Command::Undo { part: None });
    let tally = run.tally();
    assert_eq!((tally.persons, tally.withdrawn, tally.in_fields), (3, 0, 0));
}

// covers: REQ-ACC-001
#[test]
fn answers_move_question_words_to_replaced_and_count_the_new_words() {
    let mut run = Run::new("answers", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    run.say_twice(1, "size 12 mm", "size 15 mm");
    run.say_twice(2, "no water", "water");
    run.say_twice(3, "a left b", "a right b");
    assert_eq!(
        run.tally().in_questions,
        4,
        "a dropped word holds the word kept"
    );
    let questions: Vec<QuestionId> = run.dictation.board().questions.keys().copied().collect();
    run.step(&Command::Answer {
        question: questions[0],
        reply: Reply::Choose(1),
    });
    run.step(&Command::Answer {
        question: questions[1],
        reply: Reply::Typed(Spoken::new("size twelve exactly".to_owned())),
    });
    run.step(&Command::Answer {
        question: questions[2],
        reply: Reply::Choose(0),
    });
    run.step(&Command::Answer {
        question: questions[3],
        reply: Reply::Dismiss,
    });
    let tally = run.tally();
    assert_eq!(tally.in_questions, 0);
    assert_eq!(tally.replaced, 2, "left, and 12");
    assert_eq!(tally.persons, 3, "the typed words are the person's");
    assert_eq!(tally.total(), 3 + 3 + 2 + 3 + 1 + 3);
}

// covers: REQ-ACC-003
#[test]
fn undo_also_takes_out_the_words_chosen_in_answer_to_its_questions() {
    let mut run = Run::new("undo amendment", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    let question = *run.dictation.board().questions.keys().next().unwrap();
    run.step(&Command::Answer {
        question,
        reply: Reply::Choose(1),
    });
    while run.place.is_some() {
        run.place_all();
    }
    assert!(
        run.dictation
            .board()
            .items
            .iter()
            .any(|item| item.text.as_str() == "right")
    );
    run.step(&Command::Undo { part: None });
    let left: Vec<&str> = run
        .dictation
        .board()
        .items
        .iter()
        .map(|i| i.text.as_str())
        .collect();
    assert!(
        left.is_empty(),
        "words of an undone phrase stay on the page: {left:?}"
    );
    assert_eq!(run.tally().not_placed, 0);
}

/// One action of the person or the placer in the order test.
fn act(run: &mut Run, action: u8) {
    match action {
        0 => {
            run.step(&Command::Undo {
                part: Some(PartNo(1)),
            });
        }
        1 => {
            let id = run
                .dictation
                .board()
                .items
                .iter()
                .find(|i| i.owner == Owner::Engine);
            let items = vec![id.map_or(ItemId(9_999), |item| item.id)];
            run.step(&Command::Edited { items });
        }
        2 => {
            run.step(&Command::Answer {
                question: QuestionId(0),
                reply: Reply::Choose(1),
            });
        }
        3 | 4 if run.place.is_some() => {
            let mut proposal = place_everything(run.dictation.board());
            if action == 4 {
                if let Some(item) = proposal.items.first_mut() {
                    let last = item.spans.last_mut().unwrap();
                    last.words.end -= 1;
                    if last.words.is_empty() {
                        item.spans.pop();
                    }
                    if item.spans.is_empty() {
                        proposal.items.remove(0);
                    }
                }
            }
            let known = run.known.clone();
            let step = run.place(proposal);
            if refusal(&step).is_none() {
                let count = uncovered(run.dictation.board(), &known);
                let expected = if count == 0 { None } else { Some(count) };
                assert_eq!(not_covered(&step), expected, "{}", run.observer.label);
            }
        }
        3 | 4 => {
            run.step(&Command::Tick);
        }
        _ => {
            run.step(&Command::Undo { part: None });
        }
    }
}

/// Every ordering of `items`.
fn permutations(items: &[u8]) -> Vec<Vec<u8>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for index in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(index);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            all.push(tail);
        }
    }
    all
}

// covers: REQ-ACC-001, REQ-ACC-002, REQ-ACC-003
#[test]
fn undo_edit_answer_and_placement_in_every_order_keep_every_word_accounted() {
    let orders = permutations(&[0, 1, 2, 3, 4, 5]);
    assert_eq!(orders.len(), 720);
    for order in orders {
        let label = format!("order {order:?}");
        let mut run = Run::new(&label, |draft| draft.second_hearing = true);
        run.say_twice(0, "the left door is fine", "the left door is fine");
        run.place_all();
        run.say_twice(1, "no water seen", "no water seen");
        run.say_twice(2, "size 12 mm", "size 15 mm");
        for action in order {
            act(&mut run, action);
        }
        for _ in 0..4 {
            if run.place.is_none() {
                break;
            }
            let step = run.place_all();
            if refusal(&step).is_none() {
                assert_eq!(
                    run.tally().not_placed,
                    0,
                    "{label}: a free word was left out"
                );
            }
        }
    }
}

/// A proposal drawn from the seed: right, short of words, or broken in some way.
fn random_proposal(rng: &mut Rng, board: &Board) -> Proposal {
    let mut proposal = place_everything(board);
    match rng.below(5) {
        0 => {}
        1 => {
            for item in &mut proposal.items {
                if rng.chance(500) {
                    let last = item.spans.last_mut().unwrap();
                    last.words.end =
                        last.words.start + rng.below(u64::from(last.words.len())) as u32;
                    if last.words.is_empty() {
                        item.spans.pop();
                    }
                }
            }
            proposal.items.retain(|item| !item.spans.is_empty());
        }
        2 => {
            if let Some(item) = proposal.items.first().cloned() {
                proposal.items.push(item);
            }
        }
        3 => {
            if proposal.items.len() >= 2 {
                let span = proposal.items[1].spans[0];
                proposal.items[0].spans.push(span);
            } else if let Some(item) = proposal.items.first_mut() {
                let mut span = item.spans[0];
                span.words.end += 1;
                item.spans.push(span);
            }
        }
        _ => {
            let sources: Vec<(Source, u32)> = board
                .sources
                .iter()
                .map(|(source, text)| (*source, text.len()))
                .collect();
            let ids: Vec<ItemId> = board.items.iter().map(|item| item.id).collect();
            proposal.items.clear();
            for _ in 0..rng.between(0, 4) {
                let mut spans = Vec::new();
                for _ in 0..rng.between(1, 3) {
                    let (source, len) = if sources.is_empty() || rng.chance(100) {
                        (Source::Part(PartNo(50)), 3)
                    } else {
                        *rng.pick(&sources)
                    };
                    let start = rng.below(u64::from(len) + 1) as u32;
                    let end = start + rng.below(3) as u32;
                    spans.push(Span {
                        source,
                        words: WordRange { start, end },
                    });
                }
                let mut item = notes(spans);
                if !ids.is_empty() && rng.chance(300) {
                    item.keep = Some(*rng.pick(&ids));
                }
                if rng.chance(200) {
                    item.place = Place::NotPlaced;
                }
                proposal.items.push(item);
            }
        }
    }
    proposal
}

const WORDS: [&str; 9] = [
    "the", "left", "right", "no", "12", "15", "door", "water", "seen",
];

fn random_text(rng: &mut Rng) -> String {
    let count = rng.between(0, 7);
    (0..count)
        .map(|_| *rng.pick(&WORDS))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A new phrase, heard once or twice; the second hearing may differ in decisive words.
fn seeded_phrase(run: &mut Run, rng: &mut Rng, part: u32, second: bool) {
    let first = random_text(rng);
    if !second {
        run.say(part, &first);
        return;
    }
    let other = if rng.chance(500) {
        first.replace("left", "right").replace("no ", "")
    } else {
        random_text(rng)
    };
    run.say_twice(part, &first, &other);
}

/// A seeded proposal: refused as a whole, or taken with its missing words counted exactly.
fn seeded_placement(run: &mut Run, rng: &mut Rng) {
    let label = run.observer.label.clone();
    let proposal = random_proposal(rng, run.dictation.board());
    let before = run.dictation.board().items.clone();
    let known = run.known.clone();
    let step = run.place(proposal);
    if refusal(&step).is_some() {
        assert_eq!(not_covered(&step), None, "{label}");
        if left_not_placed(&step).is_none() {
            assert_eq!(run.dictation.board().items, before, "{label}: refused");
            return;
        }
        // The second refusal in a row: the core shows every left-out word itself.
        let board = run.dictation.board();
        for item in before.iter() {
            assert_eq!(
                board.items.get(item.id),
                Some(item),
                "{label}: an item moved"
            );
        }
        for item in board
            .items
            .iter()
            .filter(|item| before.get(item.id).is_none())
        {
            assert_eq!(item.owner, Owner::Engine, "{label}");
            assert_eq!(item.place, Place::NotPlaced, "{label}");
        }
        assert_eq!(
            run.tally().not_placed,
            0,
            "{label}: a left-out word is not shown"
        );
        return;
    }
    let count = uncovered(run.dictation.board(), &known);
    let expected = if count == 0 { None } else { Some(count) };
    assert_eq!(not_covered(&step), expected, "{label}: miscounted");
}

fn seeded_undo(run: &mut Run, rng: &mut Rng, parts: u32) {
    let target = if rng.chance(500) {
        None
    } else {
        Some(PartNo(rng.below(u64::from(parts) + 1) as u32))
    };
    run.step(&Command::Undo { part: target });
}

fn seeded_edit(run: &mut Run, rng: &mut Rng) {
    let ids: Vec<ItemId> = run.dictation.board().items.iter().map(|i| i.id).collect();
    if !ids.is_empty() {
        run.step(&Command::Edited {
            items: vec![*rng.pick(&ids)],
        });
    }
}

fn seeded_answer(run: &mut Run, rng: &mut Rng) {
    let open: Vec<QuestionId> = run.dictation.board().questions.keys().copied().collect();
    if open.is_empty() {
        return;
    }
    let replies = [
        Reply::Choose(0),
        Reply::Choose(1),
        Reply::Dismiss,
        Reply::Typed(Spoken::new("typed words".to_owned())),
    ];
    let reply = rng.pick(&replies).clone();
    run.step(&Command::Answer {
        question: *rng.pick(&open),
        reply,
    });
}

// covers: REQ-ACC-001, REQ-ACC-002, REQ-ACC-003
#[test]
fn seeded_placements_undos_edits_and_answers_keep_every_word_accounted() {
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let second = rng.chance(500);
        let mut run = Run::new(&format!("seed {seed}"), |draft| {
            draft.second_hearing = second
        });
        let mut part = 0;
        for _ in 0..40 {
            match rng.below(6) {
                0 | 1 if part < 6 => {
                    seeded_phrase(&mut run, &mut rng, part, second);
                    part += 1;
                }
                0..=2 if run.place.is_some() => seeded_placement(&mut run, &mut rng),
                3 => seeded_undo(&mut run, &mut rng, part),
                4 => seeded_edit(&mut run, &mut rng),
                _ => seeded_answer(&mut run, &mut rng),
            }
        }
    }
}

// Deliberate break: in crates/shruti-core/src/placement/validate.rs, `claim_word`, stop refusing
// a word claimed twice (`if seen.placed.insert(key, seen.item).is_some() && false {`). A doubled
// word then passes the check, the core's own tally finds it held twice and the step ends in
// an internal fault.
// Caught by a_placement_that_doubles_a_word_in_one_item_is_refused_and_changes_nothing (and the
// other refusal tests): the observer sees `Answer::Fault` instead of `PlacementRefused`.
