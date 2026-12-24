//! Guarantee 10, Doubt is shown: disputed words may be placed as heard, but every item that
//! holds, stands beside or jumps over the words of an open question names it and is shown to
//! confirm; answers stand where the words they replace stood; decisive words keep the word after
//! them. This file attacks it with negations lost by either hearing, sides, numbers, several
//! questions in one phrase, questions at the edges of a phrase, answers, undos and rebuilds,
//! placers that split decisive words, equivalent words, live numbers, a stopping dictation whose
//! last placement failed, and a seeded attack checked against an independent model.
#![allow(clippy::wildcard_enum_match_arm, clippy::type_complexity)]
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

use std::collections::BTreeSet;

use shruti_core::*;
use support::checks::Observer;
use support::rng::Rng;
use support::setup::*;

/// Samples in every part: two seconds, room for twenty words.
const LENGTH: usize = 32_000;

/// The recognisers of `draft()`: the first, then the fallback.
const CLOUD: RecogniserNo = RecogniserNo(0);
const LOCAL: RecogniserNo = RecogniserNo(1);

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
        let place = place_wishes(std::slice::from_ref(&step)).pop();
        Run {
            dictation,
            now: 0,
            observer,
            place,
        }
    }

    /// A dictation with two hearings of every part.
    fn twice(label: &str) -> Run {
        Run::new(label, |draft| draft.second_hearing = true)
    }

    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        if let Some(wish) = place_wishes(std::slice::from_ref(&step)).pop() {
            self.place = Some(wish);
        }
        let forgotten = step.wishes.iter().any(|wish| {
            matches!(wish, Wish::Forget(id) if self.place.as_ref().is_some_and(|p| p.id == *id))
        });
        if forgotten {
            self.place = None;
        }
        step
    }

    /// Lets `ms` pass.
    fn wait(&mut self, ms: u64) -> Step {
        self.now += ms;
        self.step(&Command::Tick)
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

    fn hear_with(&mut self, wish: WishId, text: &str, confidence: Option<u16>) -> Step {
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: confidence.map(|value| Permille::new(value).unwrap()),
            provisional: false,
        };
        self.step(&Command::Result { wish, answer })
    }

    fn hear(&mut self, wish: WishId, text: &str) -> Step {
        self.hear_with(wish, text, None)
    }

    fn fail(&mut self, wish: WishId) -> Step {
        let answer = WishAnswer::Failed(WishFailed::Unavailable);
        self.step(&Command::Result { wish, answer })
    }

    /// One hearing of a part.
    fn say(&mut self, part: u32, text: &str) -> Step {
        let wishes = self.speak(part);
        self.hear(wishes[0].id, text)
    }

    /// Two hearings of a part; returns the step of the second, where the phrase is written.
    fn say_twice(&mut self, part: u32, first: &str, second: &str) -> Step {
        let wishes = self.speak(part);
        assert_eq!(wishes.len(), 2, "both recognisers are asked at once");
        assert_eq!((wishes[0].recogniser, wishes[1].recogniser), (CLOUD, LOCAL));
        self.hear(wishes[0].id, first);
        self.hear(wishes[1].id, second)
    }

    /// Answers the placement wish awaited.
    fn place(&mut self, proposal: Proposal) -> Step {
        let wish = self.place.take().expect("a placement is awaited");
        let answer = WishAnswer::Placed(proposal);
        self.step(&Command::Result {
            wish: wish.id,
            answer,
        })
    }

    /// Answers the placement wish awaited with a proposal made from the board; a wish made
    /// before the person's last command is refused as stale and the next one is answered.
    fn place_fresh(&mut self, make: impl Fn(&Board) -> Proposal) -> Step {
        for _ in 0..2 {
            let proposal = make(self.dictation.board());
            let step = self.place(proposal);
            let stale = Failure::PlacementRefused {
                why: PlacementFault::Stale,
            };
            if !step.failures.contains(&stale) {
                return step;
            }
        }
        panic!("{}: two stale placements in a row", self.observer.label);
    }

    /// Places a proposal that must be taken.
    fn place_taken(&mut self, proposal: Proposal) -> Step {
        let step = self.place_fresh(|_| proposal.clone());
        let refused = step
            .failures
            .iter()
            .any(|failure| matches!(failure, Failure::PlacementRefused { .. }));
        assert!(
            !refused,
            "{}: refused {:?}",
            self.observer.label, step.failures
        );
        step
    }

    fn answer(&mut self, question: QuestionId, reply: Reply) -> Step {
        let step = self.step(&Command::Answer { question, reply });
        assert_eq!(step.answer, Answer::Taken, "{}", self.observer.label);
        step
    }

    fn undo(&mut self, part: u32) -> Step {
        let step = self.step(&Command::Undo {
            part: Some(PartNo(part)),
        });
        assert_eq!(step.answer, Answer::Taken, "{}", self.observer.label);
        step
    }

    fn questions(&self) -> Vec<Question> {
        self.dictation.board().questions.values().cloned().collect()
    }

    /// The only open question.
    fn question(&self) -> Question {
        let questions = self.questions();
        assert_eq!(questions.len(), 1, "{}", self.observer.label);
        questions[0].clone()
    }

    fn items(&self) -> Vec<Item> {
        self.dictation.board().items.iter().cloned().collect()
    }

    fn reading(&self) -> String {
        read(self.dictation.board())
    }

    fn phrase(&self, part: u32) -> Phrase {
        let all = phrases(&self.dictation);
        all.into_iter()
            .find(|phrase| phrase.part == PartNo(part))
            .expect("a phrase")
    }
}

/// The words of `board.reading()`, joined by one space.
fn read(board: &Board) -> String {
    let words: Vec<String> = board
        .reading()
        .into_iter()
        .map(|(source, word)| {
            let span = Span {
                source,
                words: WordRange {
                    start: word,
                    end: word + 1,
                },
            };
            board.sources.text_of(&[span]).expect("a read word exists")
        })
        .collect();
    words.join(" ")
}

fn span(part: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(part)),
        words: WordRange { start, end },
    }
}

fn amendment_span(number: u32, start: u32, end: u32) -> Span {
    Span {
        source: Source::Amendment(AmendmentNo(number)),
        words: WordRange { start, end },
    }
}

/// An item in `notes` the placer calls certain.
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

/// A proposal of one item per list of word ranges of part `part`.
fn items_of(part: u32, items: &[&[(u32, u32)]]) -> Proposal {
    let items = items.iter().map(|ranges| {
        let spans = ranges.iter().map(|(start, end)| span(part, *start, *end));
        notes(spans.collect())
    });
    Proposal {
        forms: Vec::new(),
        items: items.collect(),
    }
}

fn refused_for(step: &Step, why: PlacementFault) -> bool {
    step.failures.contains(&Failure::PlacementRefused { why })
}

fn placed_events(step: &Step) -> Vec<Placement> {
    step.events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Placed(placement) => Some(placement.clone()),
            _ => None,
        })
        .collect()
}

fn finished(step: &Step) -> bool {
    kinds(std::slice::from_ref(step))
        .iter()
        .any(|kind| matches!(kind, EventKind::Finished { .. }))
}

/// Two hearings of part 0, then a placement of `items` (word ranges of part 0) that must be
/// taken. Returns the run and the items as placed, in the order proposed.
fn place_around(label: &str, first: &str, second: &str, items: &[&[(u32, u32)]]) -> Run {
    let mut run = Run::twice(label);
    run.say_twice(0, first, second);
    run.place_taken(items_of(0, items));
    assert_eq!(run.items().len(), items.len(), "{label}");
    run
}

/// Checks that the items of a run name exactly the questions given, by index of the question in
/// id order, and that items naming one are to confirm while the others keep the placer's
/// "certain".
fn assert_named(run: &Run, expected: &[&[usize]]) {
    let label = &run.observer.label;
    let ids: Vec<QuestionId> = run.questions().iter().map(|question| question.id).collect();
    let items = run.items();
    assert_eq!(items.len(), expected.len(), "{label}");
    for (item, named) in items.iter().zip(expected) {
        let want: Vec<QuestionId> = named.iter().map(|index| ids[*index]).collect();
        let text = item.text.as_str();
        assert_eq!(item.disputes, want, "{label}: item {text:?}");
        let certainty = if want.is_empty() {
            Certainty::Certain
        } else {
            Certainty::ToConfirm
        };
        assert_eq!(item.certainty, certainty, "{label}: item {text:?}");
    }
}

// covers: REQ-DOUBT-007
#[test]
fn a_negation_lost_by_the_first_hearing_disputes_the_words_around_its_place() {
    let (first, second) = ("there is water", "there is no water");
    let run = place_around(
        "first lost, two items",
        first,
        second,
        &[&[(0, 2)], &[(2, 3)]],
    );
    let question = run.question();
    assert_eq!(question.kind, QuestionKind::HeardOnce);
    assert_eq!((question.words.start, question.words.end), (2, 2));
    assert_eq!(run.items()[0].text.as_str(), "there is");
    assert_eq!(run.items()[1].text.as_str(), "water");
    assert_named(&run, &[&[0], &[0]]);
    assert_eq!(
        run.dictation.tally().unwrap().in_questions,
        0,
        "no word waits"
    );

    let run = place_around("first lost, one item", first, second, &[&[(0, 3)]]);
    assert_eq!(run.items()[0].text.as_str(), "there is water");
    assert_named(&run, &[&[0]]);

    let run = place_around(
        "first lost, edges",
        first,
        second,
        &[&[(0, 1)], &[(1, 2)], &[(2, 3)]],
    );
    assert_named(&run, &[&[], &[0], &[0]]);
}

// covers: REQ-DOUBT-007
#[test]
fn a_negation_lost_by_the_second_hearing_disputes_the_words_around_it() {
    let (first, second) = ("there is no water", "there is water");
    let run = place_around(
        "second lost, around",
        first,
        second,
        &[&[(0, 2)], &[(3, 4)]],
    );
    let question = run.question();
    assert_eq!(question.kind, QuestionKind::HeardOnce);
    assert_eq!((question.words.start, question.words.end), (2, 3));
    assert_named(&run, &[&[0], &[0]]);
    let tally = run.dictation.tally().unwrap();
    assert_eq!((tally.in_fields, tally.in_questions), (3, 1));

    let around = &[&[(0, 2), (3, 4)][..]];
    let run = place_around("second lost, jumped", first, second, around);
    assert_eq!(
        run.items()[0].text.as_str(),
        "there is water",
        "the text lacks the word"
    );
    assert_named(&run, &[&[0]]);

    let run = place_around(
        "second lost, as heard",
        first,
        second,
        &[&[(0, 2)], &[(2, 4)]],
    );
    assert_named(&run, &[&[0], &[0]]);
    let tally = run.dictation.tally().unwrap();
    assert_eq!(
        (tally.in_fields, tally.in_questions),
        (3, 1),
        "counted once"
    );

    let run = place_around("second lost, whole", first, second, &[&[(0, 4)]]);
    assert_named(&run, &[&[0]]);
}

// covers: REQ-DOUBT-007
#[test]
fn a_side_names_its_question_on_the_left_and_on_the_right() {
    let (first, second) = ("notes on the left side", "notes on the right side");
    let items: &[&[(u32, u32)]] = &[&[(0, 2)], &[(2, 3)], &[(3, 5)]];
    let run = place_around("side", first, second, items);
    let question = run.question();
    assert_eq!(question.kind, QuestionKind::HeardDifferently);
    assert_eq!((question.words.start, question.words.end), (3, 4));
    assert_named(&run, &[&[], &[0], &[0]]);

    let (first, second) = ("the left side is fine", "the right side is fine");
    let items: &[&[(u32, u32)]] = &[&[(0, 1)], &[(1, 3)], &[(3, 4)], &[(4, 5)]];
    let run = place_around("side, right neighbour", first, second, items);
    assert_named(&run, &[&[0], &[0], &[], &[]]);
}

// covers: REQ-DOUBT-007
#[test]
fn a_number_names_its_question() {
    let (first, second) = ("size 12 rows here", "size 15 rows here");
    let items: &[&[(u32, u32)]] = &[&[(0, 1)], &[(1, 3)], &[(3, 4)]];
    let run = place_around("number", first, second, items);
    let question = run.question();
    assert_eq!((question.words.start, question.words.end), (1, 2));
    assert_named(&run, &[&[0], &[0], &[]]);
}

// covers: REQ-DOUBT-007
#[test]
fn two_questions_in_one_phrase_are_named_by_the_items_that_touch_each() {
    let (first, second) = (
        "left side and the size 12 today",
        "right side and the size 15 today",
    );
    let items: &[&[(u32, u32)]] = &[&[(0, 2)], &[(2, 4)], &[(4, 5)], &[(5, 7)]];
    let run = place_around("two questions", first, second, items);
    let questions = run.questions();
    assert_eq!(questions.len(), 2);
    assert_eq!((questions[0].words.start, questions[0].words.end), (0, 1));
    assert_eq!((questions[1].words.start, questions[1].words.end), (5, 6));
    assert_named(&run, &[&[0], &[], &[1], &[1]]);

    let run = place_around("two questions, middle", first, second, &[&[(1, 5)]]);
    assert_named(&run, &[&[0, 1]]);

    let run = place_around("two questions, whole", first, second, &[&[(0, 7)]]);
    assert_named(&run, &[&[0, 1]]);

    let apart = &[&[(0, 2), (5, 7)][..]];
    let run = place_around("two questions, apart", first, second, apart);
    assert_named(&run, &[&[0, 1]]);
}

// covers: REQ-DOUBT-007
#[test]
fn a_question_at_the_first_word_and_at_the_last_word_is_named() {
    let run = place_around(
        "first word",
        "left side only",
        "right side only",
        &[&[(0, 2)], &[(2, 3)]],
    );
    assert_named(&run, &[&[0], &[]]);

    let run = place_around(
        "first word heard once",
        "water seen here",
        "no water seen here",
        &[&[(0, 1)], &[(1, 2)], &[(2, 3)]],
    );
    let question = run.question();
    assert_eq!((question.words.start, question.words.end), (0, 0));
    assert_named(&run, &[&[0], &[], &[]]);

    let run = place_around(
        "last word",
        "the side is left",
        "the side is right",
        &[&[(0, 2)], &[(2, 3)], &[(3, 4)]],
    );
    assert_named(&run, &[&[], &[0], &[0]]);

    let run = place_around(
        "last word heard once",
        "there is water",
        "there is water no",
        &[&[(0, 2)], &[(2, 3)]],
    );
    let question = run.question();
    assert_eq!((question.words.start, question.words.end), (3, 3));
    assert_named(&run, &[&[], &[0]]);
}

// covers: REQ-DOUBT-007
#[test]
fn an_item_far_from_the_question_names_nothing() {
    let (first, second) = (
        "the notes say there is water here today",
        "the notes say there is no water here today",
    );
    let items: &[&[(u32, u32)]] = &[&[(0, 4)], &[(4, 5)], &[(5, 6)], &[(6, 8)]];
    let mut run = place_around("far", first, second, items);
    assert_eq!(run.question().words.start, 5);
    assert_named(&run, &[&[], &[0], &[0], &[]]);

    run.say_twice(1, "other words", "other words");
    run.place_fresh(|board| {
        let mut proposal = place_everything(board);
        proposal
            .items
            .retain(|item| item.spans[0].source == Source::Part(PartNo(1)));
        proposal
    });
    let other = run
        .items()
        .into_iter()
        .find(|item| item.text.as_str() == "other words")
        .expect("the other phrase is placed");
    assert!(
        other.disputes.is_empty(),
        "another phrase is never disputed"
    );
    assert_eq!(other.certainty, Certainty::Certain);
}

// covers: REQ-DOUBT-007, REQ-ATOM-002
#[test]
fn questions_come_in_the_step_of_their_phrase_before_any_placement() {
    let mut run = Run::twice("same step");
    let step = run.say_twice(
        0,
        "left side and the size 12 today",
        "right side and the size 15 today",
    );
    let kinds = kinds(std::slice::from_ref(&step));
    let phrase_at = kinds
        .iter()
        .position(|kind| matches!(kind, EventKind::Phrase(_)))
        .expect("the phrase is written in this step");
    let asked: Vec<usize> = (0..kinds.len())
        .filter(|index| matches!(kinds[*index], EventKind::Asked(_)))
        .collect();
    assert_eq!(asked.len(), 2, "both questions in the phrase's step");
    assert!(asked.iter().all(|index| *index > phrase_at));
    assert!(placed_events(&step).is_empty());
    assert_eq!(
        place_wishes(std::slice::from_ref(&step)).len(),
        1,
        "asked with the phrase"
    );

    for (index, event) in run.dictation.events().iter().enumerate() {
        let EventKind::Asked(question) = &event.kind else {
            continue;
        };
        let earlier = &run.dictation.events()[..index];
        let phrase = earlier.iter().rposition(|before| {
            matches!(&before.kind, EventKind::Phrase(phrase) if phrase.part == question.part)
        });
        let phrase = phrase.expect("its phrase comes first");
        assert_eq!(earlier[phrase].at, event.at, "in the same step");
        let between = &earlier[phrase..];
        assert!(
            !between
                .iter()
                .any(|e| matches!(e.kind, EventKind::Placed(_)))
        );
    }
}

// covers: REQ-DOUBT-007, REQ-ATOM-002
#[test]
fn a_placement_asked_before_a_phrase_still_names_the_phrases_question() {
    let mut run = Run::twice("older wish");
    run.say_twice(0, "notes here", "notes here");
    let wish = run.place.clone().expect("a placement is asked");
    run.say_twice(1, "there is no water", "there is water");
    assert_eq!(
        run.place.as_ref().map(|p| p.id),
        Some(wish.id),
        "no new wish yet"
    );
    let question = run.question();
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![
            notes(vec![span(0, 0, 2)]),
            notes(vec![span(1, 0, 2)]),
            notes(vec![span(1, 2, 4)]),
        ],
    });
    assert!(
        step.failures
            .iter()
            .all(|f| !matches!(f, Failure::PlacementRefused { .. }))
    );
    let named: Vec<Vec<QuestionId>> = run.items().iter().map(|i| i.disputes.clone()).collect();
    assert_eq!(named, [vec![], vec![question.id], vec![question.id]]);
}

// covers: REQ-DOUBT-007
#[test]
fn keeping_the_first_option_or_dismissing_replaces_the_items_that_named_the_question() {
    for reply in [Reply::Choose(0), Reply::Dismiss] {
        let label = format!("{reply:?}");
        let (first, second) = ("notes on the left side", "notes on the right side");
        let items: &[&[(u32, u32)]] = &[&[(0, 2)], &[(2, 3)], &[(3, 5)]];
        let mut run = place_around(&label, first, second, items);
        let before = run.items();
        let question = run.question();
        let step = run.answer(question.id, reply);
        let kinds = kinds(std::slice::from_ref(&step));
        assert!(matches!(kinds[0], EventKind::Answered { .. }), "{label}");
        let placed = placed_events(&step);
        assert_eq!(placed.len(), 1, "{label}: one refresh");
        let replaced: Vec<Item> = before[1..]
            .iter()
            .map(|item| Item {
                disputes: Vec::new(),
                ..item.clone()
            })
            .collect();
        let want: Vec<Change> = replaced.iter().cloned().map(Change::Replaced).collect();
        assert_eq!(placed[0].changes, want, "{label}");
        assert_eq!(
            run.items()[0],
            before[0],
            "{label}: the far item is untouched"
        );
        assert!(
            run.items().iter().all(|item| item.disputes.is_empty()),
            "{label}"
        );
        assert_eq!(run.reading(), first, "{label}");
    }
}

// covers: REQ-DOUBT-007
#[test]
fn choosing_the_second_option_removes_the_items_holding_the_replaced_words() {
    let (first, second) = ("notes on the left side", "notes on the right side");
    let items: &[&[(u32, u32)]] = &[&[(0, 2)], &[(2, 3)], &[(3, 5)]];
    let mut run = place_around("choose second", first, second, items);
    let before = run.items();
    let question = run.question();
    let step = run.answer(question.id, Reply::Choose(1));
    let placed = placed_events(&step);
    assert_eq!(placed.len(), 2, "removal, then refresh");
    assert_eq!(placed[0].changes, [Change::Removed(before[2].id)]);
    let refreshed = Item {
        disputes: Vec::new(),
        ..before[1].clone()
    };
    assert_eq!(placed[1].changes, [Change::Replaced(refreshed)]);
    assert_eq!(run.items().len(), 2);
    assert_eq!(run.reading(), "notes on the right side");
    let tally = run.dictation.tally().unwrap();
    assert_eq!(
        (tally.replaced, tally.not_placed),
        (1, 2),
        "\"side\" and \"right\" wait"
    );
    run.place_taken(place_everything(run.dictation.board()));
    assert_eq!(run.dictation.tally().unwrap().not_placed, 0);
}

// covers: REQ-DOUBT-007, REQ-DOUBT-008
#[test]
fn answering_a_negation_heard_once_keeps_the_neighbours_and_removes_an_item_jumping_it() {
    let (first, second) = ("there is water", "there is no water");
    let mut run = place_around("heard once, beside", first, second, &[&[(0, 2)], &[(2, 3)]]);
    let before = run.items();
    let step = run.answer(run.question().id, Reply::Choose(1));
    let placed = placed_events(&step);
    assert_eq!(placed.len(), 1, "nothing holds an empty range");
    let want: Vec<Change> = before
        .iter()
        .map(|item| {
            Change::Replaced(Item {
                disputes: Vec::new(),
                ..item.clone()
            })
        })
        .collect();
    assert_eq!(placed[0].changes, want);
    assert_eq!(run.reading(), "there is no water");

    let mut run = place_around("heard once, jumped", first, second, &[&[(0, 3)]]);
    let before = run.items();
    let step = run.answer(run.question().id, Reply::Choose(1));
    let placed = placed_events(&step);
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].changes, [Change::Removed(before[0].id)]);
    assert!(run.items().is_empty());
}

// covers: REQ-DOUBT-007
#[test]
fn typed_text_removes_the_items_holding_the_replaced_words() {
    let (first, second) = ("notes on the left side", "notes on the right side");
    let mut run = place_around("typed", first, second, &[&[(0, 3)], &[(3, 5)]]);
    let before = run.items();
    let typed = Reply::Typed(Spoken::new("upper".to_owned()));
    let step = run.answer(run.question().id, typed);
    let placed = placed_events(&step);
    assert_eq!(placed[0].changes, [Change::Removed(before[1].id)]);
    assert_eq!(run.reading(), "notes on the upper side");
    let amendment = run
        .dictation
        .board()
        .sources
        .get(Source::Amendment(AmendmentNo(0)));
    assert!(amendment.expect("the typed words").persons);
}

// covers: REQ-DOUBT-007
#[test]
fn answering_one_of_two_questions_leaves_the_other_named() {
    let (first, second) = (
        "left side and the size 12 today",
        "right side and the size 15 today",
    );
    let mut run = Run::twice("one of two");
    run.say_twice(0, first, second);
    run.place_taken(Proposal {
        forms: Vec::new(),
        items: vec![
            in_field("side", &[(0, 1)]),
            in_field("notes", &[(1, 5)]),
            in_field("notes", &[(5, 7)]),
        ],
    });
    let questions = run.questions();
    let before = run.items();
    let step = run.answer(questions[0].id, Reply::Choose(0));
    let placed = placed_events(&step);
    let changes = &placed.last().expect("a refresh").changes;
    assert_eq!(changes.len(), 2, "only the items whose disputes changed");
    let items = run.items();
    assert!(items[0].disputes.is_empty());
    assert_eq!(items[1].disputes, [questions[1].id]);
    assert_eq!(items[1].certainty, Certainty::ToConfirm, "still disputed");
    assert_eq!(items[2], before[2], "untouched by the answer");
}

// covers: REQ-DOUBT-007, REQ-DOUBT-008
#[test]
fn an_answer_after_a_rebuild_gives_the_same_board_as_without_the_crash() {
    let replies = [
        Reply::Choose(0),
        Reply::Choose(1),
        Reply::Dismiss,
        Reply::Typed(Spoken::new("typed words".to_owned())),
    ];
    for reply in replies {
        let label = format!("rebuild {reply:?}");
        let mut run = Run::twice(&label);
        run.say_twice(
            0,
            "left side and the size 12 today",
            "right side and the size 15 today",
        );
        run.say_twice(1, "there is water", "there is no water");
        run.place_taken(place_everything_with_questions(run.dictation.board()));
        let at = run.now + 5;
        let events = run.dictation.events().to_vec();
        let (mut rebuilt, step) = Dictation::rebuild(events, TimeMs(at)).expect("it rebuilds");
        assert!(!matches!(step.answer, Answer::Fault(_)), "{label}");
        assert_eq!(
            rebuilt.board(),
            run.dictation.board(),
            "{label}: as before the crash"
        );
        for question in run.questions() {
            run.answer(question.id, reply.clone());
            let command = Command::Answer {
                question: question.id,
                reply: reply.clone(),
            };
            let step = rebuilt.step(TimeMs(run.now), &command);
            assert_eq!(step.answer, Answer::Taken, "{label}");
            assert_eq!(rebuilt.fault(), None, "{label}");
            assert_eq!(rebuilt.board(), run.dictation.board(), "{label}");
            assert_eq!(rebuilt.tally(), run.dictation.tally(), "{label}");
            assert_eq!(read(rebuilt.board()), run.reading(), "{label}");
        }
        let replayed = Durable::replay(rebuilt.events()).expect("the journal replays");
        assert_eq!(&replayed, rebuilt.durable(), "{label}");
    }
}

// covers: REQ-DOUBT-007, REQ-DOUBT-008
#[test]
fn undoing_a_phrase_after_an_answer_takes_out_the_answers_words_and_items() {
    let mut run = Run::twice("undo after answer");
    run.say_twice(0, "notes on the left side", "notes on the right side");
    run.place_taken(place_everything_with_questions(run.dictation.board()));
    run.answer(run.question().id, Reply::Choose(1));
    run.say_twice(1, "more notes", "more notes");
    run.place_fresh(place_everything);
    assert_eq!(run.reading(), "notes on the right side more notes");
    let amendment = Source::Amendment(AmendmentNo(0));
    let holding: Vec<ItemId> = run
        .items()
        .iter()
        .filter(|item| {
            item.spans
                .iter()
                .any(|span| span.source == amendment || span.source == Source::Part(PartNo(0)))
        })
        .map(|item| item.id)
        .collect();
    assert!(!holding.is_empty(), "the answer's words were placed");
    let step = run.undo(0);
    let kinds = kinds(std::slice::from_ref(&step));
    assert!(matches!(kinds[0], EventKind::Undone { .. }));
    let removed: Vec<Change> = holding.iter().map(|id| Change::Removed(*id)).collect();
    assert_eq!(placed_events(&step)[0].changes, removed);
    let text = run
        .dictation
        .board()
        .sources
        .get(amendment)
        .expect("the amendment");
    assert_eq!(text.state(0), Some(WordState::Withdrawn));
    assert_eq!(run.reading(), "more notes");
    assert_eq!(run.items().len(), 1, "only the other phrase's item stays");
}

// covers: REQ-DOUBT-007
#[test]
fn undoing_a_phrase_with_an_open_question_closes_it_and_removes_its_items() {
    let mut run = Run::twice("undo open");
    run.say_twice(0, "there is no water", "there is water");
    run.place_taken(place_everything_with_questions(run.dictation.board()));
    assert_eq!(run.items()[0].disputes.len(), 1);
    let step = run.undo(0);
    assert!(run.questions().is_empty());
    assert!(run.items().is_empty());
    assert_eq!(placed_events(&step).len(), 1, "the removal only");
    assert_eq!(run.reading(), "");
}

// covers: REQ-DOUBT-008
#[test]
fn reading_puts_answers_where_the_replaced_words_stood() {
    let cases: [(&str, &str, Reply, &str); 9] = [
        (
            "notes on the left side",
            "notes on the right side",
            Reply::Choose(1),
            "notes on the right side",
        ),
        (
            "notes on the left side",
            "notes on the right side",
            Reply::Choose(0),
            "notes on the left side",
        ),
        (
            "notes on the left side",
            "notes on the right side",
            Reply::Dismiss,
            "notes on the left side",
        ),
        (
            "there is water",
            "there is no water",
            Reply::Choose(1),
            "there is no water",
        ),
        (
            "there is no water",
            "there is water",
            Reply::Choose(1),
            "there is water",
        ),
        (
            "water seen",
            "no water seen",
            Reply::Choose(1),
            "no water seen",
        ),
        (
            "there is water",
            "there is water no",
            Reply::Choose(1),
            "there is water no",
        ),
        (
            "size 12 mm wide",
            "size 15 cm wide",
            Reply::Choose(1),
            "size 15 cm wide",
        ),
        (
            "notes on the left side",
            "notes on the right side",
            Reply::Typed(Spoken::new("upper two".to_owned())),
            "notes on the upper two side",
        ),
    ];
    for (first, second, reply, reading) in cases {
        let label = format!("{first} / {second} {reply:?}");
        let mut run = Run::twice(&label);
        run.say_twice(0, first, second);
        assert_eq!(
            run.reading(),
            first,
            "{label}: before the answer, as written"
        );
        run.answer(run.question().id, reply);
        assert_eq!(run.reading(), reading, "{label}");
    }
}

// covers: REQ-DOUBT-008
#[test]
fn an_answer_records_the_words_it_replaces_and_the_phrase_it_answers() {
    let cases = [
        ("there is water", "there is no water", (2, 2), 1),
        ("there is no water", "there is water", (2, 3), 0),
        ("size 12 mm wide", "size 15 cm wide", (1, 3), 2),
    ];
    for (first, second, (start, end), words) in cases {
        let label = format!("{first} / {second}");
        let mut run = Run::twice(&label);
        run.say_twice(0, "words before", "words before");
        run.say_twice(1, first, second);
        run.answer(run.question().id, Reply::Choose(1));
        let board = run.dictation.board();
        let text = board
            .sources
            .get(Source::Amendment(AmendmentNo(0)))
            .expect("an amendment");
        assert_eq!(text.answers, Some(PartNo(1)), "{label}");
        assert_eq!(text.replaces, Some(WordRange { start, end }), "{label}");
        assert_eq!(text.len(), words, "{label}");
        assert!(!text.persons && !text.doubtful, "{label}");
    }
}

// covers: REQ-DOUBT-008
#[test]
fn two_questions_answered_in_reverse_order_read_in_spoken_order() {
    let mut run = Run::twice("reverse");
    run.say_twice(
        0,
        "left side and the size 12 today",
        "right side and the size 15 today",
    );
    let questions = run.questions();
    run.answer(questions[1].id, Reply::Choose(1));
    assert_eq!(run.reading(), "left side and the size 15 today");
    run.answer(questions[0].id, Reply::Choose(1));
    assert_eq!(run.reading(), "right side and the size 15 today");
}

// covers: REQ-DOUBT-008
#[test]
fn answers_of_two_phrases_read_in_the_order_spoken_not_answered() {
    let mut run = Run::twice("two phrases");
    run.say_twice(0, "left side only", "right side only");
    run.say_twice(1, "size 12 rows", "size 15 rows");
    let questions = run.questions();
    assert_eq!(questions.len(), 2);
    run.answer(questions[1].id, Reply::Choose(1));
    run.answer(questions[0].id, Reply::Choose(1));
    assert_eq!(run.reading(), "right side only size 15 rows");
    let first = run
        .dictation
        .board()
        .sources
        .get(Source::Amendment(AmendmentNo(0)));
    assert_eq!(
        first.and_then(|text| text.answers),
        Some(PartNo(1)),
        "answered first"
    );
}

// covers: REQ-DOUBT-007
#[test]
fn a_dispute_is_settled_by_its_answer_and_a_new_placement_may_be_certain() {
    for reply in [Reply::Choose(0), Reply::Choose(1), Reply::Dismiss] {
        let label = format!("settled {reply:?}");
        let mut run = Run::twice(&label);
        run.say_twice(0, "notes on the left side", "notes on the right side");
        let phrase = run.phrase(0);
        assert!(phrase.doubt.disputed && !phrase.doubt.unasked, "{label}");
        assert!(!phrase.doubt.lasts(), "{label}");
        let source = run.dictation.board().sources.get(Source::Part(PartNo(0)));
        assert!(
            !source.unwrap().doubtful,
            "{label}: an asked dispute does not last"
        );
        run.place_taken(place_everything_with_questions(run.dictation.board()));
        assert!(
            run.items()
                .iter()
                .all(|i| i.certainty == Certainty::ToConfirm),
            "{label}"
        );
        run.answer(run.question().id, reply);
        run.place_taken(place_everything(run.dictation.board()));
        assert!(!run.items().is_empty(), "{label}");
        for item in run.items() {
            assert_eq!(
                item.certainty,
                Certainty::Certain,
                "{label}: {:?}",
                item.text
            );
        }
    }
}

// covers: REQ-DOUBT-007
#[test]
fn a_dispute_past_the_limit_keeps_the_phrase_in_doubt_after_the_other_answer() {
    let mut run = Run::new("limit in phrase", |draft| {
        draft.second_hearing = true;
        draft.limits.questions_max = 1;
    });
    run.say_twice(0, "left side size 12", "right side size 15");
    let phrase = run.phrase(0);
    assert!(phrase.doubt.unasked && phrase.doubt.lasts());
    run.answer(run.question().id, Reply::Choose(0));
    run.place_taken(place_everything(run.dictation.board()));
    assert_eq!(
        run.items()[0].certainty,
        Certainty::ToConfirm,
        "the unasked dispute lasts"
    );
}

// covers: REQ-DOUBT-007
#[test]
fn a_dispute_past_the_limit_in_a_later_phrase_keeps_only_that_phrase_in_doubt() {
    let mut run = Run::new("limit across", |draft| {
        draft.second_hearing = true;
        draft.limits.questions_max = 1;
    });
    run.say_twice(0, "left side", "right side");
    run.say_twice(1, "size 12", "size 15");
    assert!(!run.phrase(0).doubt.unasked);
    assert!(run.phrase(1).doubt.unasked && run.phrase(1).doubt.disputed);
    run.answer(run.question().id, Reply::Choose(0));
    run.place_fresh(place_everything);
    let certainties: Vec<Certainty> = run.items().iter().map(|i| i.certainty).collect();
    assert_eq!(certainties, [Certainty::Certain, Certainty::ToConfirm]);

    let mut run = Run::new("limit zero", |draft| {
        draft.second_hearing = true;
        draft.limits.questions_max = 0;
    });
    run.say_twice(0, "left side", "right side");
    assert!(run.phrase(0).doubt.unasked);
    run.place_taken(place_everything(run.dictation.board()));
    assert_eq!(run.items()[0].certainty, Certainty::ToConfirm);
    assert!(run.items()[0].disputes.is_empty(), "no question to name");
}

// covers: REQ-DOUBT-007
#[test]
fn an_answer_does_not_settle_doubt_of_another_kind() {
    let mut run = Run::new("low and disputed", |draft| {
        draft.second_hearing = true;
        draft.low_confidence_permille = 500;
    });
    let wishes = run.speak(0);
    run.hear_with(wishes[0].id, "notes on the left side", Some(100));
    run.hear(wishes[1].id, "notes on the right side");
    assert!(run.phrase(0).doubt.low_confidence);
    run.answer(run.question().id, Reply::Choose(0));
    run.place_fresh(place_everything);
    assert_eq!(run.items()[0].certainty, Certainty::ToConfirm);
}

// covers: REQ-DOUBT-007
#[test]
fn a_heard_part_is_heard_once() {
    let mut run = Run::new("heard once", |_| {});
    run.say(0, "notes here");
    let step = run.wait(10);
    assert!(
        hear_wishes(std::slice::from_ref(&step)).is_empty(),
        "part 0 is heard again"
    );
    let wishes = run.speak(1);
    assert_eq!(wishes.len(), 1, "only part 1 is asked for");
}

// covers: REQ-DOUBT-007
#[test]
fn what_lasts_of_doubt() {
    let disputed = Doubt {
        disputed: true,
        ..Doubt::default()
    };
    assert!(!disputed.lasts() && !disputed.is_settled());
    assert!(
        Doubt {
            unasked: true,
            ..disputed
        }
        .lasts()
    );
    assert!(
        Doubt {
            provisional: true,
            ..disputed
        }
        .lasts()
    );
    assert!(
        Doubt {
            low_confidence: true,
            ..disputed
        }
        .lasts()
    );
    assert!(
        Doubt {
            unchecked: true,
            ..disputed
        }
        .lasts()
    );
    assert!(!Doubt::default().lasts() && Doubt::default().is_settled());
}

// covers: REQ-HALT-003
#[test]
fn a_stopping_dictation_asks_once_more_after_a_failed_placement() {
    let mut run = Run::new("fail while stopping", |_| {});
    run.say(0, "notes here");
    let first = run.place.clone().expect("a placement");
    let step = run.step(&Command::Stop {
        next_part: PartNo(1),
    });
    assert!(!finished(&step), "the placement is awaited");
    let step = run.fail(first.id);
    assert!(
        step.failures
            .contains(&Failure::PlacementFailed { wish: first.id })
    );
    assert!(!finished(&step));
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(again.len(), 1, "one more placement");
    let step = run.fail(again[0].id);
    assert!(finished(&step), "only once");
    assert!(place_wishes(std::slice::from_ref(&step)).is_empty());
}

// covers: REQ-HALT-003
#[test]
fn a_placement_failed_refused_or_timed_out_before_stop_is_asked_again_at_stop() {
    for how in ["failed", "refused", "timed out"] {
        let mut run = Run::new(how, |_| {});
        run.say(0, "notes here");
        let wish = run.place.clone().expect("a placement");
        match how {
            "failed" => {
                run.fail(wish.id);
            }
            "refused" => {
                let bad = Proposal {
                    forms: Vec::new(),
                    items: vec![ProposedItem {
                        place: Place::Field {
                            field: FieldId("nowhere".to_owned()),
                            row: 0,
                        },
                        ..notes(vec![span(0, 0, 2)])
                    }],
                };
                let step = run.place(bad.clone());
                assert!(refused_for(&step, PlacementFault::UnknownField));
                let again = place_wishes(std::slice::from_ref(&step));
                assert_eq!(again[0].refused, Some(PlacementFault::UnknownField));
                let step = run.place(bad);
                assert!(
                    place_wishes(std::slice::from_ref(&step)).is_empty(),
                    "asked once"
                );
            }
            _ => {
                let budget = run.dictation.settings().limits().place_budget_ms;
                let step = run.wait(budget + 10);
                assert!(
                    step.failures
                        .contains(&Failure::PlacementFailed { wish: wish.id })
                );
            }
        }
        run.place = None;
        let step = run.step(&Command::Stop {
            next_part: PartNo(1),
        });
        assert!(!finished(&step), "{how}");
        assert_eq!(place_wishes(std::slice::from_ref(&step)).len(), 1, "{how}");
        let step = run.place(place_everything(run.dictation.board()));
        assert!(finished(&step), "{how}");
        assert_eq!(
            run.dictation.tally().unwrap().not_placed,
            0,
            "{how}: placed at the end"
        );
    }
}

// covers: REQ-HALT-003
#[test]
fn a_stopping_dictation_whose_last_placement_was_taken_finishes_at_once() {
    let mut run = Run::new("taken", |_| {});
    run.say(0, "notes here");
    let wish = run.place.clone().expect("a placement");
    run.fail(wish.id);
    run.say(1, "more notes");
    run.place_taken(place_everything(run.dictation.board()));
    let step = run.step(&Command::Stop {
        next_part: PartNo(2),
    });
    assert!(finished(&step), "a taken placement since the failure");
    assert!(place_wishes(std::slice::from_ref(&step)).is_empty());
}

// covers: REQ-HALT-003
#[test]
fn the_one_more_placement_that_times_out_ends_the_dictation() {
    let mut run = Run::new("retry times out", |_| {});
    run.say(0, "notes here");
    let wish = run.place.clone().expect("a placement");
    run.fail(wish.id);
    run.step(&Command::Stop {
        next_part: PartNo(1),
    });
    let budget = run.dictation.settings().limits().place_budget_ms;
    let step = run.wait(budget + 10);
    assert!(finished(&step), "no third placement");
    assert!(place_wishes(std::slice::from_ref(&step)).is_empty());
}

// covers: REQ-DOUBT-009
#[test]
fn a_decisive_word_split_from_the_next_is_refused_as_a_whole() {
    let cases: [(&str, &[&[(u32, u32)]], bool); 8] = [
        ("there is no water", &[&[(0, 3)], &[(3, 4)]], false),
        (
            "there is no water",
            &[&[(0, 2)], &[(2, 3)], &[(3, 4)]],
            false,
        ),
        ("size 12 mm", &[&[(0, 2)], &[(2, 3)]], false),
        ("the left. door", &[&[(0, 2)], &[(2, 3)]], true),
        ("is it left? yes", &[&[(0, 3)], &[(3, 4)]], true),
        ("there is no water", &[&[(0, 3)]], false),
        ("there is no water", &[&[(0, 2), (3, 4)], &[(2, 3)]], false),
        ("there is no", &[&[(0, 2)], &[(2, 3)]], true),
    ];
    for (text, items, taken) in cases {
        let label = format!("{text} {items:?}");
        let mut run = Run::new(&label, |_| {});
        run.say(0, text);
        let events = run.dictation.events().len();
        let step = run.place(items_of(0, items));
        assert_eq!(
            !refused_for(&step, PlacementFault::SplitsDecisive),
            taken,
            "{label}"
        );
        if !taken {
            assert_eq!(
                run.dictation.events().len(),
                events,
                "{label}: nothing changed"
            );
            assert!(run.items().is_empty(), "{label}");
        }
    }
}

// covers: REQ-DOUBT-009
#[test]
fn a_decisive_word_kept_with_the_next_in_one_item_is_taken() {
    let mut run = Run::new("together", |_| {});
    run.say(0, "there is no water");
    let together = &[&[(0, 2)][..], &[(2, 3), (3, 4)][..]];
    run.place_taken(items_of(0, together));
    assert_eq!(run.items()[1].text.as_str(), "no water");
}

// covers: REQ-DOUBT-009
#[test]
fn a_decisive_word_may_be_placed_when_the_next_is_the_persons() {
    let mut run = Run::new("person holds next", |_| {});
    run.say(0, "there is no water");
    run.place_taken(items_of(0, &[&[(0, 2)], &[(3, 4)]]));
    let water = run.items()[1].id;
    run.step(&Command::Edited { items: vec![water] });
    run.place_taken(items_of(0, &[&[(0, 3)]]));
    assert_eq!(run.items().len(), 2);
}

// covers: REQ-DOUBT-009, REQ-DOUBT-007
#[test]
fn a_decisive_word_may_be_placed_when_the_next_waits_in_a_question() {
    let mut run = Run::twice("question holds next");
    run.say_twice(0, "no left side", "no right side");
    run.place_taken(items_of(0, &[&[(0, 1)]]));
    assert_eq!(
        run.items()[0].disputes.len(),
        1,
        "it stands beside the question"
    );
}

// covers: REQ-DOUBT-009, REQ-DOUBT-008
#[test]
fn words_chosen_in_an_answer_keep_their_decisive_word_with_the_next() {
    let mut run = Run::twice("answer decisive");
    run.say_twice(0, "size 12 mm wide", "size 15 cm wide");
    run.answer(run.question().id, Reply::Choose(1));
    let source = Source::Amendment(AmendmentNo(0));
    let text = run
        .dictation
        .board()
        .sources
        .get(source)
        .expect("an amendment");
    assert_eq!(text.decisive, [true, false]);
    assert!(text.binds_next(0) && !text.binds_next(1));
    let split = Proposal {
        forms: Vec::new(),
        items: vec![
            notes(vec![amendment_span(0, 0, 1)]),
            notes(vec![amendment_span(0, 1, 2)]),
        ],
    };
    let step = run.place_fresh(|_| split.clone());
    assert!(refused_for(&step, PlacementFault::SplitsDecisive));
    let wish = place_wishes(std::slice::from_ref(&step));
    assert_eq!(wish.len(), 1, "a refused placement is asked once more");
    assert_eq!(
        wish[0].refused,
        Some(PlacementFault::SplitsDecisive),
        "told why"
    );
    run.say_twice(1, "more", "more");
    run.place_taken(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![amendment_span(0, 0, 2)])],
    });
    assert_eq!(run.items()[0].text.as_str(), "15 cm");

    let mut run = Run::twice("typed decisive");
    run.say_twice(0, "size 12 mm wide", "size 15 cm wide");
    run.answer(
        run.question().id,
        Reply::Typed(Spoken::new("no 18 cm".to_owned())),
    );
    let text = run
        .dictation
        .board()
        .sources
        .get(source)
        .expect("typed words");
    assert_eq!(text.decisive, [true, true, false]);
}

// covers: REQ-DOUBT-002
#[test]
fn equivalent_words_raise_no_question() {
    let equivalents = |draft: &mut SettingsDraft| {
        draft.second_hearing = true;
        let groups = vec![vec!["18".to_owned(), "eighteen".to_owned()]];
        draft.languages[0].equivalents = groups;
    };
    let pairs = [
        ("size 18 mm", "size eighteen mm", false),
        ("size Eighteen, mm", "size 18 mm", false),
        ("size 18 mm", "size 19 mm", true),
        ("size eighteen mm", "size 19 mm", true),
        ("size 18 left", "size eighteen right", true),
    ];
    for (first, second, disputed) in pairs {
        let label = format!("{first} / {second}");
        let mut run = Run::new(&label, equivalents);
        run.say_twice(0, first, second);
        assert_eq!(run.phrase(0).doubt.disputed, disputed, "{label}");
        assert_eq!(run.questions().is_empty(), !disputed, "{label}");
    }
    let mut run = Run::twice("without equivalents");
    run.say_twice(0, "size 18 mm", "size eighteen mm");
    assert!(run.phrase(0).doubt.disputed, "not equivalent unless listed");
}

/// An item in field `field` of the words `start..end` of part 0.
fn in_field(field: &str, ranges: &[(u32, u32)]) -> ProposedItem {
    ProposedItem {
        place: Place::Field {
            field: FieldId(field.to_owned()),
            row: 0,
        },
        ..notes(
            ranges
                .iter()
                .map(|(start, end)| span(0, *start, *end))
                .collect(),
        )
    }
}

// covers: REQ-DOUBT-009
#[test]
fn a_field_that_holds_a_decisive_word_alone_may_take_it_apart_from_the_next() {
    let cases: [(&str, Vec<ProposedItem>, bool); 6] = [
        (
            "the left door",
            vec![
                in_field("side", &[(1, 2)]),
                in_field("notes", &[(0, 1), (2, 3)]),
            ],
            true,
        ),
        ("the left door", vec![in_field("side", &[(1, 2)])], true),
        (
            "there is no water",
            vec![
                in_field("side", &[(2, 3)]),
                in_field("notes", &[(0, 2), (3, 4)]),
            ],
            true,
        ),
        (
            "the left door",
            vec![
                in_field("summary", &[(1, 2)]),
                in_field("notes", &[(0, 1), (2, 3)]),
            ],
            false,
        ),
        (
            "the left door",
            vec![in_field("notes", &[(0, 2)]), in_field("side", &[(2, 3)])],
            false,
        ),
        (
            "size 12 mm",
            vec![in_field("side", &[(0, 2)]), in_field("notes", &[(2, 3)])],
            true,
        ),
    ];
    for (text, items, taken) in cases {
        let label = format!("{text} {items:?}");
        let mut run = Run::new(&label, |_| {});
        assert!(
            run.dictation
                .settings()
                .layout()
                .holds_alone(&FieldId("side".to_owned()))
        );
        run.say(0, text);
        let step = run.place(Proposal {
            forms: Vec::new(),
            items,
        });
        assert_eq!(
            !refused_for(&step, PlacementFault::SplitsDecisive),
            taken,
            "{label}"
        );
        assert_eq!(run.items().is_empty(), !taken, "{label}");
    }
}

// covers: REQ-DOUBT-009, REQ-HALT-003
#[test]
fn a_refused_placement_is_asked_again_once_with_its_reason() {
    let split = || items_of(0, &[&[(0, 3)], &[(3, 4)]]);
    let mut run = Run::new("asked again", |_| {});
    let step = run.say(0, "there is no water");
    assert_eq!(place_wishes(std::slice::from_ref(&step))[0].refused, None);
    let step = run.place(split());
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(again.len(), 1, "asked once more");
    assert_eq!(again[0].refused, Some(PlacementFault::SplitsDecisive));
    let step = run.place(split());
    assert!(refused_for(&step, PlacementFault::SplitsDecisive));
    assert!(
        place_wishes(std::slice::from_ref(&step)).is_empty(),
        "only once"
    );
    assert!(run.place.is_none());

    let step = run.say(1, "more words");
    let fresh = place_wishes(std::slice::from_ref(&step));
    assert_eq!(fresh.len(), 1, "a new phrase asks again");
    assert_eq!(fresh[0].refused, None);
    let step = run.place(split());
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(
        again[0].refused,
        Some(PlacementFault::SplitsDecisive),
        "retry allowed again"
    );
    run.place_taken(place_everything(run.dictation.board()));

    run.step(&Command::Edited {
        items: vec![run.items()[0].id],
    });
    let step = run.place(Proposal {
        forms: Vec::new(),
        items: vec![notes(vec![span(9, 0, 1)])],
    });
    assert!(refused_for(&step, PlacementFault::SourceGone));
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(
        again[0].refused,
        Some(PlacementFault::SourceGone),
        "a taken one resets it"
    );
}

// covers: REQ-DOUBT-009
#[test]
fn a_stale_placement_is_asked_again_without_a_reason() {
    let mut run = Run::new("stale", |_| {});
    run.say(0, "notes here");
    run.say(1, "more notes");
    run.step(&Command::Undo { part: None });
    let step = run.place(place_everything(run.dictation.board()));
    assert!(refused_for(&step, PlacementFault::Stale));
    let again = place_wishes(std::slice::from_ref(&step));
    assert_eq!(again.len(), 1);
    assert_eq!(
        again[0].refused, None,
        "stale is not a refusal of the placer's work"
    );
}

// covers: REQ-DOUBT-002
#[test]
fn an_equivalence_group_of_two_decisive_words_is_refused_by_the_settings_check() {
    let groups: [(&[&str], bool); 5] = [
        (&["15", "50"], false),
        (&["left", "right"], false),
        (&["Left", "right."], false),
        (&["18", "eighteen"], true),
        (&["left", "l"], true),
    ];
    for (group, valid) in groups {
        let mut draft = draft();
        draft.languages[0].equivalents = vec![group.iter().map(|w| (*w).to_owned()).collect()];
        let checked = Settings::check(&draft);
        assert_eq!(checked.is_ok(), valid, "{group:?}");
        if let Err(problems) = checked {
            let inconsistent = problems
                .iter()
                .any(|problem| matches!(problem, SettingsProblem::Inconsistent { .. }));
            assert!(inconsistent, "{group:?}: {problems:?}");
        }
    }
}

/// Live readings of one part answered with `texts` in turn; the settled words of each.
fn settled_words(texts: &[&str]) -> Vec<String> {
    let (mut dictation, _) = start_with(|draft| draft.live_words = true);
    let mut texts = texts.iter();
    let mut settled = Vec::new();
    for (index, frame) in frames(0, 0, 100 * FRAME).into_iter().enumerate() {
        let at = index as u64 * 100;
        let step = dictation.step(TimeMs(at), &Command::Sound(frame));
        let wishes = step.wishes.iter().filter_map(|wish| match wish {
            Wish::ReadLive(live) => Some(live.id),
            Wish::Hear(_) | Wish::Place(_) | Wish::Forget(_) => None,
        });
        for wish in wishes.collect::<Vec<_>>() {
            let Some(text) = texts.next() else { continue };
            let answer = WishAnswer::Live {
                text: Spoken::new((*text).to_owned()),
            };
            let answered = dictation.step(TimeMs(at + 10), &Command::Result { wish, answer });
            settled.extend(answered.live.iter().map(|w| w.settled.as_str().to_owned()));
        }
    }
    settled
}

// covers: REQ-LIVE-001
#[test]
fn the_last_word_of_a_reading_and_a_number_at_the_end_never_settle_yet() {
    assert_eq!(settled_words(&["the left", "the left"]), ["", "the"]);
    assert_eq!(
        settled_words(&["size 30", "size 30", "size 30 mm", "size 35 mm wide"]),
        ["", "size", "size", "size"],
    );
    assert_eq!(
        settled_words(&["size 30 mm wide", "size 30 mm wide"]),
        ["", "size 30 mm"],
        "a number followed by a word may settle"
    );
    assert_eq!(
        settled_words(&["no no water", "no no water"]),
        ["", "no no"]
    );
}

/// The questions an item touches, worked out apart from the core: it holds a word of the
/// question or the word just before or after it, or its words start before and end after it.
fn expected_disputes(board: &Board, item: &Item) -> Vec<QuestionId> {
    let touches = |question: &&Question| {
        let source = Source::Part(question.part);
        let words: Vec<i64> = item
            .spans
            .iter()
            .filter(|span| span.source == source)
            .flat_map(|span| span.words.start..span.words.end)
            .map(i64::from)
            .collect();
        let (Some(low), Some(high)) = (words.iter().min(), words.iter().max()) else {
            return false;
        };
        let start = i64::from(question.words.start);
        let end = i64::from(question.words.end);
        let near = words.iter().any(|word| *word >= start - 1 && *word <= end);
        near || (*low < start && *high >= end)
    };
    board
        .questions
        .values()
        .filter(touches)
        .map(|q| q.id)
        .collect()
}

/// What the seeded attack knows: the answers that replaced words, and the phrases undone.
#[derive(Default)]
struct Model {
    /// Part, words replaced, the words chosen, typed by the person.
    replaced: Vec<(u32, WordRange, Vec<String>, bool)>,
    undone: BTreeSet<u32>,
    spoken: Vec<u32>,
}

/// The reading the model expects. Words the person typed stay theirs when the phrase goes.
fn expected_reading(run: &Run, model: &Model) -> String {
    let mut out: Vec<String> = Vec::new();
    for phrase in phrases(&run.dictation) {
        let part = phrase.part.0;
        let gone = model.undone.contains(&part);
        let words: Vec<&str> = phrase.text.as_str().split_whitespace().collect();
        let answers = model
            .replaced
            .iter()
            .filter(|r| r.0 == part && (!gone || r.3));
        let answers: Vec<_> = answers.collect();
        for index in 0..=words.len() as u32 {
            for answer in answers.iter().filter(|r| r.1.start == index) {
                out.extend(answer.2.iter().cloned());
            }
            let replaced = model
                .replaced
                .iter()
                .any(|r| r.0 == part && r.1.holds(index));
            if (index as usize) < words.len() && !gone && !replaced {
                out.push(words[index as usize].to_owned());
            }
        }
    }
    out.join(" ")
}

fn check_model(run: &Run, model: &Model) {
    let label = &run.observer.label;
    let board = run.dictation.board();
    for item in board
        .items
        .iter()
        .filter(|item| item.owner == Owner::Engine)
    {
        let text = item.text.as_str();
        assert_eq!(
            item.disputes,
            expected_disputes(board, item),
            "{label}: {text:?}"
        );
        let disputed = !item.disputes.is_empty();
        assert!(
            !disputed || item.certainty == Certainty::ToConfirm,
            "{label}: {text:?}"
        );
    }
    assert_eq!(run.reading(), expected_reading(run, model), "{label}");
}

/// Runs of free words of one source, broken at random but never after a word that binds the
/// next.
fn runs_of(
    source: Source,
    text: &SourceText,
    persons: &BTreeSet<(Source, u32)>,
    rng: &mut Rng,
) -> Vec<Span> {
    let free =
        |word: u32| text.state(word) == Some(WordState::Live) && !persons.contains(&(source, word));
    let mut spans = Vec::new();
    let mut start: Option<u32> = None;
    let close = |start: u32, end: u32| Span {
        source,
        words: WordRange { start, end },
    };
    for word in 0..text.len() {
        if !free(word) {
            spans.extend(start.take().map(|from| close(from, word)));
            continue;
        }
        let from = *start.get_or_insert(word);
        if !text.binds_next(word) && rng.chance(350) {
            spans.push(close(from, word + 1));
            start = None;
        }
    }
    spans.extend(start.map(|from| close(from, text.len())));
    spans
}

/// A valid placement at random: runs of free words, some left out, grouped into items of one to
/// three spans in any order, in any field or not placed, called certain or not.
fn random_proposal(board: &Board, rng: &mut Rng) -> Proposal {
    let (persons, _) = held_words(board);
    let mut pool = Vec::new();
    for (source, text) in board.sources.iter().filter(|(_, text)| !text.persons) {
        pool.extend(runs_of(*source, text, &persons, rng));
    }
    pool.retain(|_| !rng.chance(150));
    let mut items = Vec::new();
    while !pool.is_empty() {
        let take = (rng.between(1, 3) as usize).min(pool.len());
        let spans: Vec<Span> = (0..take)
            .map(|_| pool.swap_remove(rng.below(pool.len() as u64) as usize))
            .collect();
        let place = if rng.chance(200) {
            Place::NotPlaced
        } else {
            Place::Field {
                field: FieldId((*rng.pick(&["notes", "summary", "side"])).to_owned()),
                row: 0,
            }
        };
        let certainty = *rng.pick(&[Certainty::Certain, Certainty::ToConfirm]);
        items.push(ProposedItem {
            keep: None,
            place,
            certainty,
            spans,
        });
    }
    Proposal {
        forms: Vec::new(),
        items,
    }
}

/// A second hearing of `first`: sides and numbers swapped, negations dropped or added.
fn mishear(first: &[&str], rng: &mut Rng) -> String {
    let mut out: Vec<&str> = Vec::new();
    for word in first {
        if rng.chance(100) {
            out.push("no");
        }
        let heard = match *word {
            "left" if rng.chance(300) => "right",
            "right" if rng.chance(300) => "left",
            "12" if rng.chance(300) => "15",
            "no" if rng.chance(300) => continue,
            other => other,
        };
        out.push(heard);
    }
    if out.is_empty() {
        return first.join(" ");
    }
    out.join(" ")
}

fn random_speak(run: &mut Run, model: &mut Model, rng: &mut Rng) {
    let words = [
        "the", "left", "right", "no", "12", "side", "water", "is", "seen.", "left.",
    ];
    let part = model.spoken.len() as u32;
    let count = rng.between(1, 7);
    let first: Vec<&str> = (0..count).map(|_| *rng.pick(&words)).collect();
    let second = mishear(&first, rng);
    run.say_twice(part, &first.join(" "), &second);
    model.spoken.push(part);
}

fn random_answer(run: &mut Run, model: &mut Model, rng: &mut Rng) {
    let questions = run.questions();
    if questions.is_empty() {
        return;
    }
    let question = rng.pick(&questions).clone();
    let reply = match rng.below(4) {
        0 => Reply::Choose(0),
        1 => Reply::Dismiss,
        2 => Reply::Choose(1),
        _ => Reply::Typed(Spoken::new("typed no words".to_owned())),
    };
    let chosen = match &reply {
        Reply::Choose(1) => Some((question.options[1].as_str().to_owned(), false)),
        Reply::Typed(text) => Some((text.as_str().to_owned(), true)),
        Reply::Choose(_) | Reply::Dismiss => None,
    };
    if let Some((text, typed)) = chosen {
        let words = text.split_whitespace().map(str::to_owned).collect();
        model
            .replaced
            .push((question.part.0, question.words, words, typed));
    }
    run.answer(question.id, reply);
}

fn random_undo_or_edit(run: &mut Run, model: &mut Model, rng: &mut Rng) {
    let engine: Vec<ItemId> = run
        .items()
        .iter()
        .filter(|item| item.owner == Owner::Engine)
        .map(|item| item.id)
        .collect();
    if rng.chance(500) && !engine.is_empty() {
        let id = *rng.pick(&engine);
        run.step(&Command::Edited { items: vec![id] });
        return;
    }
    let heard: Vec<u32> = phrases(&run.dictation)
        .iter()
        .map(|phrase| phrase.part.0)
        .collect();
    let live: Vec<u32> = heard
        .into_iter()
        .filter(|p| !model.undone.contains(p))
        .collect();
    if live.is_empty() {
        return;
    }
    let part = *rng.pick(&live);
    run.undo(part);
    model.undone.insert(part);
}

fn random_place(run: &mut Run, rng: &mut Rng) {
    if run.place.is_none() {
        return;
    }
    let proposal = random_proposal(run.dictation.board(), rng);
    let step = run.place(proposal);
    for failure in &step.failures {
        let wrong = matches!(failure, Failure::PlacementRefused { why }
            if *why != PlacementFault::Stale);
        assert!(
            !wrong,
            "{}: a valid placement was refused: {failure:?}",
            run.observer.label
        );
    }
}

// covers: REQ-DOUBT-007, REQ-DOUBT-008, REQ-DOUBT-009
#[test]
fn seeded_placements_answers_and_undos_always_name_their_disputes_and_read_in_order() {
    for seed in 0..150_u64 {
        let mut rng = Rng::new(seed);
        let limit = if rng.chance(300) { rng.below(3) } else { 256 };
        let mut run = Run::new(&format!("seed {seed}"), |draft| {
            draft.second_hearing = true;
            draft.limits.questions_max = limit;
        });
        let mut model = Model::default();
        for _ in 0..14 {
            match rng.below(7) {
                0 | 1 if model.spoken.len() < 4 => random_speak(&mut run, &mut model, &mut rng),
                0..=2 => random_place(&mut run, &mut rng),
                3 | 4 => random_answer(&mut run, &mut model, &mut rng),
                5 => random_place(&mut run, &mut rng),
                _ => random_undo_or_edit(&mut run, &mut model, &mut rng),
            }
            check_model(&run, &model);
        }
    }
}

// Deliberate breaks, each made on the build server copy only and caught as named:
//
// 1. Items name no question: in src/placement/disputes.rs make `disputes_of` find nothing,
//    `low < zone_end && high > zone_start` → `low < zone_end && high > zone_start && false`.
//    Caught by a_negation_lost_by_the_first_hearing_disputes_the_words_around_its_place and
//    the seeded attack (the core's own check agrees with itself, the model does not).
// 2. No word beside counts: in disputes.rs `saturating_sub(1)` → `saturating_sub(0)` and
//    `saturating_add(1)` → `saturating_add(0)`. Caught by
//    a_side_names_its_question_on_the_left_and_on_the_right.
// 3. Reading skips answers: in src/placement/reading.rs `range.start == word` →
//    `range.start == word.wrapping_add(1000)`. Caught by
//    reading_puts_answers_where_the_replaced_words_stood.
// 4. No refresh after an answer: in src/dictation/person_commands.rs, `fn refresh_disputes`,
//    `if changes.is_empty() {` → `if true || changes.is_empty() {`. Caught by
//    keeping_the_first_option_or_dismissing_replaces_the_items_that_named_the_question.
// 5. An answered dispute lasts: in src/dictation/durable.rs `phrase.doubt.lasts()` →
//    `!phrase.doubt.is_settled()`. Caught by
//    a_dispute_is_settled_by_its_answer_and_a_new_placement_may_be_certain.
// 6. Unasked disputes forgotten: in src/dictation/commit.rs `phrase.doubt.unasked = count > room`
//    → `phrase.doubt.unasked = false`. Caught by
//    a_dispute_past_the_limit_keeps_the_phrase_in_doubt_after_the_other_answer.
// 7. No placement retried at stop: in src/dictation/stepper.rs
//    `if stopping && self.work.last_place_failed` → `if false && stopping && ...`. Caught by
//    a_stopping_dictation_asks_once_more_after_a_failed_placement.
// 8. Decisive words split: in src/placement/sources.rs `decisive && !ends` → `false && !ends`.
//    Caught by a_decisive_word_split_from_the_next_is_refused_as_a_whole.
// 9. Equivalents ignored: in src/model/language.rs, `compared_form`,
//    `self.same.get(&normal).cloned().unwrap_or(normal)` → `normal`. Caught by
//    equivalent_words_raise_no_question.
// 11. A field holding words alone ignored: in src/placement/validate.rs
//    `if stands_alone(*item) {` → `if false && stands_alone(*item) {`. Caught by
//    a_field_that_holds_a_decisive_word_alone_may_take_it_apart_from_the_next.
// 12. No retry after a refusal: in src/dictation/results.rs `if !self.work.refusal_retried {`
//    → `if false {`. Caught by a_refused_placement_is_asked_again_once_with_its_reason.
// 13. Decisive equivalents allowed: in src/model/language.rs `if decisive.len() > 1 {` →
//    `if decisive.len() > 9 {`. Caught by
//    an_equivalence_group_of_two_decisive_words_is_refused_by_the_settings_check.
// 10. Numbers at the end settle: in src/recognition/live.rs `while point > 0` →
//    `while false && point > 0`. Caught by
//    the_last_word_of_a_reading_and_a_number_at_the_end_never_settle_yet.
