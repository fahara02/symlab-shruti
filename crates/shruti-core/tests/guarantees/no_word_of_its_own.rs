//! Guarantee 8, No word of its own: placed text is what a recogniser returned. This file attacks
//! it with placers that point past their sources, at words that are gone, at sources that never
//! were, and that try to turn left into right, then rebuilds every item's text from the heard
//! texts in the events and compares it word for word.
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

/// A dictation, its clock, the checks of every step, and the placement wish awaited.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
    place: Option<PlaceWish>,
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
        }
    }

    /// One command, checked by the observer and by the heard texts.
    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        texts_are_heard_words(&self.dictation, &self.observer.label);
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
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

    fn texts(&self) -> Vec<String> {
        let items = self.dictation.board().items.iter();
        items.map(|item| item.text.as_str().to_owned()).collect()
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

/// The words of every source, rebuilt from the events alone: phrases as the recogniser wrote
/// them, and amendments from the options chosen or the text typed, numbered as they came.
fn heard_words(dictation: &Dictation) -> BTreeMap<Source, Vec<String>> {
    let mut words = BTreeMap::new();
    let mut options: BTreeMap<QuestionId, Vec<Spoken>> = BTreeMap::new();
    let mut amendments = 0;
    let split = |text: &str| {
        text.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for event in dictation.events() {
        match &event.kind {
            EventKind::Phrase(phrase) => {
                words.insert(Source::Part(phrase.part), split(phrase.text.as_str()));
            }
            EventKind::Asked(question) => {
                options.insert(question.id, question.options.clone());
            }
            EventKind::Answered { question, reply } => {
                let chosen = match reply {
                    Reply::Choose(0) | Reply::Dismiss => None,
                    Reply::Choose(index) => options[question].get(*index as usize).cloned(),
                    Reply::Typed(text) => Some(text.clone()),
                };
                if let Some(text) = chosen {
                    let source = Source::Amendment(AmendmentNo(amendments));
                    words.insert(source, split(text.as_str()));
                    amendments += 1;
                }
            }
            EventKind::Corrected { with, .. } => {
                // A spoken correction copies heard words of its own phrase, never others.
                let heard = &words[&with.source];
                let copied = heard[with.words.start as usize..with.words.end as usize].to_vec();
                words.insert(Source::Amendment(AmendmentNo(amendments)), copied);
                amendments += 1;
            }
            EventKind::LateText { part, text } => {
                words.insert(Source::Part(*part), split(text.as_str()));
            }
            EventKind::Started(_)
            | EventKind::Rebuilt { .. }
            | EventKind::NotHeard(_)
            | EventKind::Discarded { .. }
            | EventKind::Missing(_)
            | EventKind::LanguageSet { .. }
            | EventKind::FocusSet(_)
            | EventKind::Paused
            | EventKind::Unpaused
            | EventKind::Undone { .. }
            | EventKind::Edited { .. }
            | EventKind::Placed(_)
            | EventKind::Stopping { .. }
            | EventKind::Finished { .. }
            | EventKind::LeftNotPlaced { .. }
            | EventKind::Spoken { .. }
            | EventKind::NotCarriedOut(_)
            | EventKind::PlaceAsked
            | EventKind::FieldAdded(_) => {}
        }
    }
    words
}

/// Every item's text is the heard words its spans point at, joined by one space.
fn texts_are_heard_words(dictation: &Dictation, label: &str) {
    let heard = heard_words(dictation);
    for item in dictation.board().items.iter() {
        let mut expected: Vec<&str> = Vec::new();
        for span in &item.spans {
            let words = heard
                .get(&span.source)
                .unwrap_or_else(|| panic!("{label}: an item points at a source nobody heard"));
            let range = span.words.start as usize..span.words.end as usize;
            let piece = words
                .get(range)
                .unwrap_or_else(|| panic!("{label}: an item points past its source"));
            expected.extend(piece.iter().map(String::as_str));
        }
        assert_eq!(
            item.text.as_str(),
            expected.join(" "),
            "{label}: an item has its own word"
        );
    }
}

// covers: REQ-WORD-001
#[test]
fn a_proposed_item_has_spans_and_no_text() {
    // Built with every field named: a text field added to the proposal would not compile here.
    let item = ProposedItem {
        keep: None,
        place: Place::NotPlaced,
        certainty: Certainty::Certain,
        spans: vec![span(0, 0, 1)],
    };
    let proposal = Proposal {
        forms: Vec::new(),
        items: vec![item],
    };
    assert_eq!(proposal.items.len(), 1);
}

// covers: REQ-WORD-001
#[test]
fn item_text_is_the_heard_words_joined_by_one_space() {
    let mut run = Run::new("joined", |_| {});
    run.say(0, "  the  left\tdoor,   is FINE \n");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 5)])],
    });
    assert_eq!(run.texts(), ["the left door, is FINE"]);
}

// covers: REQ-WORD-001
#[test]
fn a_placer_that_turns_left_into_right_can_only_point_at_a_heard_right() {
    let mut run = Run::new("left into right", |_| {});
    run.say(0, "the left door and the right hand");
    // The placer wants "right door": the only way is to point at the heard "right". A decisive
    // word may stand apart from the word after it only in a field that holds it alone.
    let mut side = notes(vec![span(0, 5, 6), span(0, 2, 3)]);
    let split = run.place(Proposal {
        forms: Vec::new(),
        items: vec![side.clone()],
    });
    assert_eq!(
        refusal(&split),
        Some(PlacementFault::SplitsDecisive),
        "right without hand"
    );
    side.place = Place::Field {
        field: FieldId("side".to_owned()),
        row: 0,
    };
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![side],
    });
    assert!(placed(&step));
    assert_eq!(run.texts(), ["right door"]);
    run.say(1, "the left door");
    // In a phrase without "right" there is nothing to point at: past the end is refused.
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(1, 3, 4)])],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::SpanOutOfRange));
    assert_eq!(run.texts(), ["right door"]);
    let all: Vec<&str> = "the left door and the right hand the left door"
        .split(' ')
        .collect();
    for text in run.texts() {
        for word in text.split(' ') {
            assert!(all.contains(&word), "{word} was never heard");
        }
    }
}

// covers: REQ-WORD-001
#[test]
fn a_kept_item_gets_its_text_rebuilt_from_its_new_spans() {
    let mut run = Run::new("kept", |_| {});
    run.say(0, "one two three");
    run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 1)])],
    });
    let id = run.dictation.board().items.iter().next().unwrap().id;
    run.say(1, "four five");
    let mut item = notes(vec![span(1, 1, 2), span(0, 1, 3)]);
    item.keep = Some(id);
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![item],
    });
    assert!(placed(&step));
    assert_eq!(
        run.dictation.board().items.get(id).unwrap().text.as_str(),
        "five two three"
    );
}

// covers: REQ-WORD-002
#[test]
fn spans_outside_their_source_are_refused() {
    let cases = [
        (span(0, 0, 4), PlacementFault::SpanOutOfRange),
        (span(0, 3, 4), PlacementFault::SpanOutOfRange),
        (span(0, 2, 9), PlacementFault::SpanOutOfRange),
        (span(0, 0, u32::MAX), PlacementFault::SpanOutOfRange),
        (
            span(0, u32::MAX - 1, u32::MAX),
            PlacementFault::SpanOutOfRange,
        ),
        (span(0, 2, 2), PlacementFault::EmptySpan),
        (span(0, 3, 1), PlacementFault::EmptySpan),
        (span(0, u32::MAX, 0), PlacementFault::EmptySpan),
    ];
    for (bad, why) in cases {
        let mut run = Run::new("outside", |_| {});
        run.say(0, "left door rust");
        let step = run.place(Proposal {
            forms: Vec::new(),
            items: vec![notes(vec![span(0, 0, 1)]), notes(vec![bad])],
        });
        assert_eq!(refusal(&step), Some(why), "{bad:?}");
        assert!(run.dictation.board().items.is_empty(), "{bad:?}");
    }
}

// covers: REQ-WORD-002
#[test]
fn an_item_without_spans_is_refused() {
    let mut run = Run::new("no spans", |_| {});
    run.say(0, "left door");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![])],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::EmptySpan));
}

// covers: REQ-WORD-002
#[test]
fn spans_of_sources_that_never_were_are_refused() {
    let unknown = [
        Span {
            source: Source::Part(PartNo(7)),
            words: WordRange { start: 0, end: 1 },
        },
        Span {
            source: Source::Part(PartNo(1)),
            words: WordRange { start: 0, end: 1 },
        },
        Span {
            source: Source::Amendment(AmendmentNo(0)),
            words: WordRange { start: 0, end: 1 },
        },
        Span {
            source: Source::Amendment(AmendmentNo(u32::MAX)),
            words: WordRange { start: 0, end: 1 },
        },
    ];
    for bad in unknown {
        let mut run = Run::new("unknown source", |_| {});
        run.say(0, "left door");
        let step = run.place(Proposal {
            forms: Vec::new(),
            items: vec![notes(vec![span(0, 0, 2), bad])],
        });
        assert_eq!(refusal(&step), Some(PlacementFault::SourceGone), "{bad:?}");
        assert!(run.dictation.board().items.is_empty());
    }
}

// covers: REQ-WORD-002
#[test]
fn spans_of_withdrawn_words_are_refused() {
    for bad in [span(1, 0, 1), span(1, 1, 2), span(1, 0, 2)] {
        let mut run = Run::new("withdrawn", |_| {});
        run.say(0, "left door");
        run.place_all();
        run.say(1, "right hand");
        run.place_all();
        run.step(&Command::Undo {
            part: Some(PartNo(1)),
        });
        let step = run.place(Proposal {
            forms: Vec::new(),
            items: vec![notes(vec![span(0, 0, 2)]), notes(vec![bad])],
        });
        assert_eq!(refusal(&step), Some(PlacementFault::SourceGone), "{bad:?}");
        assert_eq!(run.texts(), ["left door"], "{bad:?}");
    }
}

/// A phrase whose question was answered with the second hearing's "right".
fn answered_right() -> Run {
    let mut run = Run::new("replaced", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    run.place_all();
    let question = *run.dictation.board().questions.keys().next().unwrap();
    run.step(&Command::Answer {
        question,
        reply: Reply::Choose(1),
    });
    run
}

// covers: REQ-WORD-002
#[test]
fn spans_of_replaced_words_are_refused_and_the_chosen_words_are_the_second_hearings() {
    let mut run = answered_right();
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)])],
    });
    assert_eq!(refusal(&step), Some(PlacementFault::SourceGone));
    let mut run = answered_right();
    let amendment = Span {
        source: Source::Amendment(AmendmentNo(0)),
        words: WordRange { start: 0, end: 1 },
    };
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 1), amendment, span(0, 2, 3)])],
    });
    assert!(placed(&step));
    assert_eq!(
        run.texts(),
        ["the right door"],
        "right came from the second hearing"
    );
}

// covers: REQ-WORD-001, REQ-DOUBT-007
#[test]
fn words_waiting_in_a_question_are_placed_as_heard_and_the_item_says_so() {
    let mut run = Run::new("question words", |draft| draft.second_hearing = true);
    run.say_twice(0, "the left door", "the right door");
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(0, 0, 3)])],
    });
    assert!(placed(&step));
    assert_eq!(run.texts(), ["the left door"], "the text is as heard");
    let item = run.dictation.board().items.iter().next().unwrap().clone();
    assert_eq!(
        item.disputes,
        vec![QuestionId(0)],
        "the item names its question"
    );
    assert_eq!(item.certainty, Certainty::ToConfirm);
}

/// A proposal drawn from the seed, pointing anywhere, near or past the words heard.
fn random_proposal(rng: &mut Rng, board: &Board) -> Proposal {
    let mut sources: Vec<(Source, u32)> = board
        .sources
        .iter()
        .map(|(source, text)| (*source, text.len()))
        .collect();
    sources.push((Source::Part(PartNo(40)), 2));
    sources.push((Source::Amendment(AmendmentNo(9)), 2));
    if rng.chance(300) {
        return place_everything(board);
    }
    let mut items = Vec::new();
    for _ in 0..rng.between(1, 4) {
        let mut spans = Vec::new();
        for _ in 0..rng.between(1, 3) {
            let (source, len) = *rng.pick(&sources);
            let start = rng.below(u64::from(len) + 2) as u32;
            let end = start + rng.between(0, 3) as u32;
            spans.push(Span {
                source,
                words: WordRange { start, end },
            });
        }
        items.push(notes(spans));
    }
    Proposal {
        forms: Vec::new(),
        items,
    }
}

// covers: REQ-WORD-001, REQ-WORD-002
#[test]
fn seeded_placers_never_put_a_word_that_was_not_heard_there() {
    let phrases = [
        "the left door",
        "no water seen",
        "size 12 mm",
        "right hand",
        "a b c d",
    ];
    for seed in 0..400_u64 {
        let mut rng = Rng::new(seed);
        let label = format!("seed {seed}");
        let mut run = Run::new(&label, |draft| draft.second_hearing = true);
        let mut part = 0;
        for _ in 0..30 {
            match rng.below(5) {
                0 if part < 5 => {
                    let first = *rng.pick(&phrases);
                    let second = first.replace("left", "right").replace("12", "15");
                    let second = if rng.chance(500) {
                        first.to_owned()
                    } else {
                        second
                    };
                    run.say_twice(part, first, &second);
                    part += 1;
                }
                1 => {
                    let open: Vec<QuestionId> =
                        run.dictation.board().questions.keys().copied().collect();
                    if let Some(question) = open.first() {
                        run.step(&Command::Answer {
                            question: *question,
                            reply: Reply::Choose(rng.below(2) as u32),
                        });
                    }
                }
                2 => {
                    run.step(&Command::Undo { part: None });
                }
                _ if run.place.is_some() => {
                    let proposal = random_proposal(&mut rng, run.dictation.board());
                    run.place(proposal);
                }
                _ => {
                    run.step(&Command::Tick);
                }
            }
        }
        let heard: Vec<String> = heard_words(&run.dictation)
            .into_values()
            .flatten()
            .collect();
        for text in run.texts() {
            for word in text.split(' ') {
                assert!(
                    heard.iter().any(|h| h == word),
                    "{label}: {word} was never heard"
                );
            }
        }
    }
}

// Deliberate break: in crates/shruti-core/src/placement/validate.rs, `build_item`, let the core
// write a word of its own: `text: Spoken::new(text.replace("left", "right")),`. The item's text
// then differs from its spans; the core's tally refuses it as an internal fault.
// Caught by item_text_is_the_heard_words_joined_by_one_space, spans_of_withdrawn_words_are_refused
// and seeded_placers_never_put_a_word_that_was_not_heard_there (the observer sees
// `Answer::Fault`). The left-into-right test does not catch it: it never places a "left".
