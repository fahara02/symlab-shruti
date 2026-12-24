//! Guarantee 9, The user's text is the user's: what a person typed or corrected is never changed,
//! moved or overwritten by the engine. This file attacks it with placements that keep, cover,
//! move or leave out the person's items, placements prepared before an edit, undo or answer,
//! typed answers, and seeded runs where the person and late placements interleave.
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
#![allow(dead_code)]

#[path = "../support/mod.rs"]
mod support;

use std::collections::BTreeMap;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// Samples in every part: two seconds, room for sixteen words.
const LENGTH: usize = 32_000;

/// A dictation, its clock, the checks of every step, the placement wish awaited, and the
/// person's items as they were when they became the person's.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    place: Option<PlaceWish>,
    persons: BTreeMap<ItemId, Item>,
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
            persons: BTreeMap::new(),
        }
    }

    /// One command, checked by the observer; the person's items must stand as they were.
    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let before = self.dictation.board().clone();
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        let label = &self.observer.label;
        for event in &step.events {
            if let EventKind::Edited { items } = &event.kind {
                for id in items {
                    let mut item = before.items.get(*id).cloned().expect("edited a known item");
                    item.owner = Owner::Person;
                    self.persons.insert(*id, item);
                }
            }
        }
        for (id, item) in &self.persons {
            assert_eq!(
                self.dictation.board().items.get(*id),
                Some(item),
                "{label}: changed"
            );
        }
        for source in self
            .dictation
            .board()
            .sources
            .iter()
            .filter(|(_, t)| t.persons)
        {
            for item in self.dictation.board().items.iter() {
                let engine = item.owner == Owner::Engine;
                let typed = item.spans.iter().any(|span| span.source == *source.0);
                assert!(!(engine && typed), "{label}: the engine placed typed words");
            }
        }
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
            assert_eq!(wish.owner_revision, self.dictation.durable().owner_revision);
            self.place = Some(wish);
        }
        step
    }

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

    fn say(&mut self, part: u32, text: &str) -> Step {
        let wishes = self.speak(part);
        self.hear(wishes[0].id, text)
    }

    fn say_twice(&mut self, part: u32, first: &str, second: &str) -> Step {
        let wishes = self.speak(part);
        assert_eq!(wishes.len(), 2, "both recognisers are asked at once");
        self.hear(wishes[0].id, first);
        self.hear(wishes[1].id, second)
    }

    fn place(&mut self, proposal: Proposal) -> Step {
        let wish = self.place.take().expect("a placement is awaited");
        self.answer_place(wish.id, proposal)
    }

    fn answer_place(&mut self, wish: WishId, proposal: Proposal) -> Step {
        let answer = WishAnswer::Placed(proposal);
        self.step(&Command::Result { wish, answer })
    }

    fn place_all(&mut self) -> Step {
        let proposal = place_everything(self.dictation.board());
        self.place(proposal)
    }

    fn edit_first(&mut self) -> ItemId {
        let id = self
            .dictation
            .board()
            .items
            .iter()
            .next()
            .expect("an item")
            .id;
        let step = self.step(&Command::Edited { items: vec![id] });
        assert_eq!(step.answer, Answer::Taken);
        id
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

fn placed(step: &Step) -> bool {
    step.events
        .iter()
        .any(|event| matches!(event.kind, EventKind::Placed(_)))
}

/// Part 0 placed and its item edited; part 1 heard, its placement awaited and fresh.
fn edited_scene(label: &str) -> (Run, ItemId) {
    let mut run = Run::new(label, |_| {});
    run.say(0, "the left door");
    run.place_all();
    let id = run.edit_first();
    run.say(1, "more words");
    (run, id)
}

// covers: REQ-USER-001
#[test]
fn an_edited_item_belongs_to_the_person() {
    let (run, id) = edited_scene("owner");
    let item = run.dictation.board().items.get(id).unwrap();
    assert_eq!(item.owner, Owner::Person);
    assert_eq!(item.text.as_str(), "the left door");
}

// covers: REQ-USER-001
#[test]
fn a_placement_that_keeps_the_persons_item_is_refused() {
    let (mut run, id) = edited_scene("keep");
    let mut item = notes(vec![span(1, 0, 2)]);
    item.keep = Some(id);
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![item],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::PersonsItem));
    assert!(!placed(&step));
}

// covers: REQ-USER-001
#[test]
fn a_placement_that_moves_the_persons_item_to_another_field_is_refused() {
    let (mut run, id) = edited_scene("move");
    let mut item = notes(vec![span(1, 0, 2)]);
    item.keep = Some(id);
    item.place = Place::Field {
        field: FieldId("summary".to_owned()),
        row: 0,
    };
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![item],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::PersonsItem));
}

// covers: REQ-USER-001
#[test]
fn a_placement_that_covers_the_persons_words_is_refused() {
    for covering in [span(0, 0, 3), span(0, 2, 3), span(0, 1, 2)] {
        let (mut run, _) = edited_scene("cover");
        let step = run.place(Proposal {
            forms: Vec::new(),
            items: vec![notes(vec![span(1, 0, 2)]), notes(vec![covering])],
        });
        assert_eq!(
            refusal(&step),
            Some(PlacementFault::PersonsWords),
            "{covering:?}"
        );
        assert!(!placed(&step));
    }
}

// covers: REQ-USER-001
#[test]
fn a_placement_that_leaves_the_persons_item_out_does_not_remove_it() {
    let (mut run, id) = edited_scene("leave out");
    let before = run.dictation.board().items.get(id).cloned().unwrap();
    let step = run.place(Proposal::default());
    assert_eq!(refusal(&step), None);
    assert_eq!(run.dictation.board().items.get(id), Some(&before));
    let step = run.step(&Command::Edited { items: vec![id] });
    assert_eq!(
        step.answer,
        Answer::AlreadyHad,
        "editing it again counts once"
    );
}

// covers: REQ-USER-001
#[test]
fn an_item_spanning_two_phrases_stays_whole_when_one_is_undone() {
    let mut run = Run::new("span two", |_| {});
    run.say(0, "a b");
    run.place_all();
    run.say(1, "c d");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 2), span(1, 0, 2)])],
    });
    let id = run.edit_first();
    for part in [1, 0] {
        let step = run.step(&Command::Undo {
            part: Some(PartNo(part)),
        });
        assert!(kinds(&[step]).contains(&EventKind::Undone {
            part: PartNo(part),
            kept: vec![id],
        }));
    }
    assert_eq!(
        run.dictation.board().items.get(id).unwrap().text.as_str(),
        "a b c d"
    );
}

// covers: REQ-USER-002
#[test]
fn a_placement_prepared_before_an_edit_is_refused_as_stale_and_a_new_one_is_asked() {
    let mut run = Run::new("stale edit", |_| {});
    run.say(0, "the left door");
    run.place_all();
    run.say(1, "more words");
    let old = run.place.take().unwrap();
    let id = run.edit_first();
    assert!(run.place.is_none(), "one placement at a time");
    let step = run.answer_place(old.id, place_everything(run.dictation.board()));
    assert_eq!(refusal(&step), Some(PlacementFault::Stale));
    assert!(!placed(&step));
    let new = run.place.clone().expect("a new placement is asked for");
    assert!(new.owner_revision > old.owner_revision);
    let step = run.place_all();
    assert!(placed(&step));
    assert_eq!(
        run.dictation.board().items.get(id).unwrap().owner,
        Owner::Person
    );
}

// covers: REQ-USER-002
#[test]
fn a_stale_placement_is_refused_even_when_it_is_harmless() {
    let mut run = Run::new("stale harmless", |_| {});
    run.say(0, "a b c");
    run.place_all();
    run.say(1, "d e");
    let old = run.place.take().unwrap();
    run.edit_first();
    let step = run.answer_place(old.id, Proposal::default());
    assert_eq!(refusal(&step), Some(PlacementFault::Stale));
    assert!(run.place.is_some());
}

// covers: REQ-USER-002
#[test]
fn a_placement_prepared_before_an_undo_is_refused_as_stale() {
    let mut run = Run::new("stale undo", |_| {});
    run.say(0, "a b c");
    run.place_all();
    run.say(1, "d e");
    let old = run.place.take().unwrap();
    run.step(&Command::Undo {
        part: Some(PartNo(0)),
    });
    let step = run.answer_place(old.id, place_everything(run.dictation.board()));
    assert_eq!(refusal(&step), Some(PlacementFault::Stale));
    assert!(run.place.is_some(), "a new placement is asked for");
}

// covers: REQ-USER-002
#[test]
fn a_placement_prepared_before_an_answer_is_refused_as_stale() {
    for reply in [
        Reply::Choose(0),
        Reply::Choose(1),
        Reply::Dismiss,
        Reply::Typed(Spoken::new("my words".to_owned())),
    ] {
        let mut run = Run::new("stale answer", |draft| draft.second_hearing = true);
        run.say_twice(0, "the left door", "the right door");
        let old = run.place.take().unwrap();
        run.step(&Command::Answer {
            question: QuestionId(0),
            reply: reply.clone(),
        });
        let step = run.answer_place(old.id, place_everything(run.dictation.board()));
        assert_eq!(refusal(&step), Some(PlacementFault::Stale), "{reply:?}");
        assert!(
            run.place.is_some(),
            "{reply:?}: a new placement is asked for"
        );
        let step = run.place_all();
        assert!(placed(&step), "{reply:?}");
    }
}

// covers: REQ-USER-002
#[test]
fn a_new_phrase_or_a_change_that_counts_nothing_does_not_make_a_placement_stale() {
    let mut run = Run::new("fresh", |_| {});
    run.say(0, "a b c");
    run.step(&Command::Edited {
        items: vec![ItemId(42)],
    });
    run.step(&Command::Undo {
        part: Some(PartNo(5)),
    });
    run.say(1, "d e");
    let step = run.place_all();
    assert_eq!(refusal(&step), None);
    assert!(placed(&step));
}

// covers: REQ-USER-003
#[test]
fn an_undo_names_the_persons_items_and_leaves_them_alone() {
    let mut run = Run::new("undo names", |_| {});
    run.say(0, "a b c d");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 2)]), notes(vec![span(0, 2, 4)])],
    });
    let ids: Vec<ItemId> = run.dictation.board().items.iter().map(|i| i.id).collect();
    run.step(&Command::Edited {
        items: vec![ids[1]],
    });
    let step = run.step(&Command::Undo { part: None });
    assert!(kinds(&[step]).contains(&EventKind::Undone {
        part: PartNo(0),
        kept: vec![ids[1]],
    }));
    assert!(
        run.dictation.board().items.get(ids[0]).is_none(),
        "the engine's item went"
    );
    assert_eq!(
        run.dictation
            .board()
            .items
            .get(ids[1])
            .unwrap()
            .text
            .as_str(),
        "c d"
    );
    assert_eq!(run.dictation.tally().unwrap().persons, 2);
}

// covers: REQ-USER-003
#[test]
fn an_undo_without_person_items_names_none() {
    let mut run = Run::new("undo none", |_| {});
    run.say(0, "a b");
    run.place_all();
    let step = run.step(&Command::Undo { part: None });
    assert!(kinds(&[step]).contains(&EventKind::Undone {
        part: PartNo(0),
        kept: vec![],
    }));
}

// covers: REQ-USER-004
#[test]
fn typed_answer_text_is_the_persons_and_never_placed() {
    let mut run = Run::new("typed", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    run.place_all();
    run.step(&Command::Answer {
        question: QuestionId(0),
        reply: Reply::Typed(Spoken::new("my own two".to_owned())),
    });
    let typed = Source::Amendment(AmendmentNo(0));
    assert!(run.dictation.board().sources.get(typed).unwrap().persons);
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![Span {
            source: typed,
            words: WordRange { start: 0, end: 3 },
        }])],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::PersonsWords));
    let retry = run
        .place
        .clone()
        .expect("a refused placement is asked once more");
    assert_eq!(retry.refused, Some(PlacementFault::PersonsWords));
    run.step(&Command::Undo { part: None });
    let step = run.place_all();
    assert_eq!(
        refusal(&step),
        Some(PlacementFault::Stale),
        "the retry predates the undo"
    );
    let wish = run.place.clone().expect("a fresh placement is asked for");
    let step = run.answer_place(
        wish.id,
        Proposal {
            forms: Vec::new(),
            items: vec![notes(vec![Span {
                source: typed,
                words: WordRange { start: 1, end: 2 },
            }])],
        },
    );
    assert_eq!(refusal(&step), Some(PlacementFault::PersonsWords));
    assert_eq!(run.dictation.tally().unwrap().persons, 3);
}

/// Answers a placement wish; the person may act while it is on its way, and the placer may try
/// to take the person's item back. A placement prepared before the person's change is stale.
fn place_while_the_person_acts(run: &mut Run, rng: &mut Rng, wish: &PlaceWish) {
    if rng.chance(400) {
        let first = run.dictation.board().items.iter().next().map(|i| i.id);
        if let Some(id) = first {
            run.step(&Command::Edited { items: vec![id] });
        }
    }
    let mut proposal = place_everything(run.dictation.board());
    let person = run.persons.keys().next().copied();
    if let (true, Some(id), Some(first)) = (rng.chance(300), person, proposal.items.first_mut()) {
        first.keep = Some(id);
    }
    let fresh = wish.owner_revision == run.dictation.durable().owner_revision;
    run.place = None;
    let step = run.answer_place(wish.id, proposal);
    if !fresh {
        let label = &run.observer.label;
        assert_eq!(refusal(&step), Some(PlacementFault::Stale), "{label}");
    }
}

// covers: REQ-USER-001, REQ-USER-002, REQ-USER-003, REQ-USER-004
#[test]
fn seeded_typing_while_placements_are_on_their_way_never_touches_the_persons_text() {
    for seed in 0..300_u64 {
        let mut rng = Rng::new(seed);
        let label = format!("seed {seed}");
        let mut run = Run::new(&label, |draft| draft.second_hearing = true);
        let mut part = 0;
        let mut old_wishes: Vec<PlaceWish> = Vec::new();
        for _ in 0..40 {
            match rng.below(7) {
                0 if part < 6 => {
                    let first = *rng.pick(&["the left door", "no water", "size 12", "a b c"]);
                    let second = first.replace("left", "right").replace("12", "15");
                    run.say_twice(part, first, &second);
                    part += 1;
                }
                1 => {
                    let ids: Vec<ItemId> = run
                        .dictation
                        .board()
                        .items
                        .iter()
                        .map(|item| item.id)
                        .collect();
                    if !ids.is_empty() {
                        run.step(&Command::Edited {
                            items: vec![*rng.pick(&ids)],
                        });
                    }
                }
                2 => {
                    run.step(&Command::Undo { part: None });
                }
                3 => {
                    let open: Vec<QuestionId> =
                        run.dictation.board().questions.keys().copied().collect();
                    if !open.is_empty() {
                        let replies = [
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
                }
                4 if !old_wishes.is_empty() => {
                    // A late answer to a wish already answered or replaced.
                    let wish = rng.pick(&old_wishes).id;
                    run.answer_place(wish, place_everything(run.dictation.board()));
                }
                _ if run.place.is_some() => {
                    let wish = run.place.clone().unwrap();
                    old_wishes.push(wish.clone());
                    place_while_the_person_acts(&mut run, &mut rng, &wish);
                }
                _ => {
                    run.step(&Command::Tick);
                }
            }
        }
    }
}

// Deliberate break: in crates/shruti-core/src/placement/items.rs, `changes_to`, stop sparing the
// person's items (`.filter(|item| item.owner == Owner::Engine)` → `.filter(|_| true)`): a
// placement that leaves a person's item out then removes it.
// Caught by a_placement_that_leaves_the_persons_item_out_does_not_remove_it.
