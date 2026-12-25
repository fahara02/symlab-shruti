//! Placement on request: the host asks for a new placement although nothing new was heard
//! (`Command::PlaceAgain`), and adds a field without a new start (`Command::AddField`). Every
//! step is checked by the observer, which rebuilds the state from the events each time.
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

use shruti_core::*;
use support::checks::Observer;
use support::setup::*;

/// Samples in every part: two seconds.
const LENGTH: usize = 32_000;

/// A dictation, its clock and the checks of every step.
struct Run {
    dictation: Dictation,
    now: u64,
    observer: Observer,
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
        }
    }

    fn step(&mut self, command: &Command) -> Step {
        self.now += 10;
        let step = self.dictation.step(TimeMs(self.now), command);
        self.observer.see(&self.dictation, &step, true);
        step
    }

    /// Speaks a part and answers its hearing; returns the steps.
    fn say(&mut self, part: u32, text: &str) -> Vec<Step> {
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
        let hear = hear_wishes(&steps).pop().expect("a hear wish");
        let answer = WishAnswer::Heard {
            text: Spoken::new(text.to_owned()),
            confidence: None,
            provisional: false,
        };
        steps.push(self.step(&Command::Result {
            wish: hear.id,
            answer,
        }));
        steps
    }

    /// Answers a place wish with a proposal.
    fn place(&mut self, wish: &PlaceWish, proposal: Proposal) -> Step {
        self.step(&Command::Result {
            wish: wish.id,
            answer: WishAnswer::Placed(proposal),
        })
    }

    /// Answers a place wish with every live word in `notes`.
    fn place_all(&mut self, wish: &PlaceWish) -> Step {
        let proposal = place_everything(self.dictation.board());
        self.place(wish, proposal)
    }
}

fn place_wish_of(step: &Step) -> Option<PlaceWish> {
    place_wishes(std::slice::from_ref(step)).pop()
}

fn has_event(step: &Step, tag: u8) -> bool {
    step.events.iter().any(|event| event.kind.tag() == tag)
}

// covers: REQ-AGAIN-001
#[test]
fn after_a_persons_move_place_again_gives_a_place_wish() {
    let mut run = Run::new("place again after a move", |_| {});
    let steps = run.say(0, "the left door is fine");
    let wish = place_wishes(&steps)
        .pop()
        .expect("a place wish after the phrase");
    let placed = run.place_all(&wish);
    assert!(place_wish_of(&placed).is_none(), "nothing more to place");
    // The person moves the item to another field in the host's page: it is theirs now.
    let item = run.dictation.board().items.iter().next().unwrap().id;
    let edited = run.step(&Command::Edited { items: vec![item] });
    if let Some(wish) = place_wish_of(&edited) {
        let step = run.place(&wish, Proposal::default());
        assert!(place_wish_of(&step).is_none());
    }
    // Nothing new was heard, and still the host gets a place wish when it asks.
    let again = run.step(&Command::PlaceAgain);
    assert_eq!(again.answer, Answer::Taken);
    assert!(has_event(&again, EventKind::PlaceAsked.tag()));
    let wishes = place_wishes(std::slice::from_ref(&again));
    assert_eq!(wishes.len(), 1, "exactly one place wish");
    let step = run.place(&wishes[0], Proposal::default());
    assert!(
        place_wish_of(&step).is_none(),
        "and no more after its answer"
    );
    let lines = history(run.dictation.events());
    assert!(lines.iter().any(|line| line.what == Happened::PlaceAsked));
}

// covers: REQ-AGAIN-001
#[test]
fn place_again_while_placing_gives_exactly_one_more_wish_afterwards() {
    let mut run = Run::new("place again while placing", |_| {});
    let steps = run.say(0, "no water seen");
    let first = place_wishes(&steps).pop().expect("a place wish");
    for _ in 0..2 {
        let again = run.step(&Command::PlaceAgain);
        assert_eq!(again.answer, Answer::Taken);
        assert!(
            place_wish_of(&again).is_none(),
            "no second wish while one is under way"
        );
    }
    let answered = run.place_all(&first);
    let wishes = place_wishes(std::slice::from_ref(&answered));
    assert_eq!(wishes.len(), 1, "one new wish once the first is answered");
    assert!(wishes[0].id.number > first.id.number);
    let last = run.place(&wishes[0], Proposal::default());
    assert!(place_wish_of(&last).is_none(), "exactly one more, not two");
}

// covers: REQ-AGAIN-001
#[test]
fn place_again_with_placement_off_is_ignored_with_its_reason() {
    let mut run = Run::new("placement off", |draft| draft.placement = false);
    run.say(0, "no water seen");
    let seq = run.dictation.events().len();
    let again = run.step(&Command::PlaceAgain);
    assert_eq!(again.answer, Answer::Ignored(Ignored::PlacementOff));
    assert!(again.events.is_empty() && again.wishes.is_empty());
    assert_eq!(run.dictation.events().len(), seq);
}

// covers: REQ-AGAIN-001, REQ-LAYOUT-001
#[test]
fn a_finished_dictation_refuses_both() {
    let mut run = Run::new("finished", |_| {});
    run.step(&Command::Stop {
        next_part: PartNo(0),
    });
    assert!(run.dictation.is_finished());
    let again = run.step(&Command::PlaceAgain);
    assert_eq!(again.answer, Answer::Refused(Refused::Finished));
    let add = run.step(&Command::AddField {
        field: FieldDraft::plain("extra"),
    });
    assert_eq!(add.answer, Answer::Refused(Refused::Finished));
}

// covers: REQ-LAYOUT-001
#[test]
fn a_field_added_without_a_new_start_takes_words_and_items_keep_their_places() {
    let mut run = Run::new("add a field", |_| {});
    let steps = run.say(0, "the left door is fine");
    let wish = place_wishes(&steps).pop().unwrap();
    run.place_all(&wish);
    let items_before = run.dictation.board().items.clone();
    let fields_before = run.dictation.settings().layout().len();
    let added = run.step(&Command::AddField {
        field: FieldDraft::plain("extra"),
    });
    assert_eq!(added.answer, Answer::Taken);
    assert!(has_event(&added, 22));
    assert_eq!(run.dictation.settings().layout().len(), fields_before + 1);
    let extra = FieldId("extra".to_owned());
    assert_eq!(
        run.dictation.settings().layout().shape(&extra),
        Some(FieldShape::Plain)
    );
    assert_eq!(run.dictation.board().items, items_before, "items stay");
    let wish = place_wish_of(&added).expect("a place wish for the new field");
    // The cursor and a placement may use the new field from now on.
    let focus = run.step(&Command::Focus(Focus {
        field: Some(extra.clone()),
        row: 0,
        only: false,
    }));
    assert_eq!(focus.answer, Answer::Taken);
    let mut proposal = place_everything(run.dictation.board());
    proposal.items[0].place = Place::Field {
        field: extra.clone(),
        row: 0,
    };
    proposal.items[0].keep = Some(items_before.iter().next().unwrap().id);
    let placed = run.place(&wish, proposal);
    assert!(
        placed.failures.is_empty(),
        "the new field takes words: {:?}",
        placed.failures
    );
    let item = run.dictation.board().items.iter().next().unwrap().clone();
    assert_eq!(
        item.place,
        Place::Field {
            field: extra,
            row: 0
        }
    );
    let lines = history(run.dictation.events());
    assert!(lines.iter().any(|line| matches!(
        &line.what,
        Happened::FieldAdded { field } if field.0 == "extra"
    )));
}

// covers: REQ-LAYOUT-001
#[test]
fn a_group_is_added_with_its_fields_in_rows() {
    let mut run = Run::new("add a group", |_| {});
    let group = FieldDraft {
        id: "parts".to_owned(),
        fields: vec![FieldDraft::plain("part"), FieldDraft::alone("count")],
        ..FieldDraft::default()
    };
    let added = run.step(&Command::AddField { field: group });
    assert_eq!(added.answer, Answer::Taken);
    let layout = run.dictation.settings().layout();
    let shape = |id: &str| layout.shape(&FieldId(id.to_owned()));
    assert_eq!(shape("parts"), Some(FieldShape::Group));
    assert_eq!(shape("part"), Some(FieldShape::InRows));
    assert!(layout.holds_alone(&FieldId("count".to_owned())));
}

// covers: REQ-LAYOUT-001
#[test]
fn a_field_the_check_refuses_changes_nothing_and_its_problems_are_listed() {
    let mut run = Run::new("bad field", |_| {});
    let settings_before = run.dictation.settings().clone();
    let seq = run.dictation.events().len();
    let too_deep = FieldDraft {
        id: "outer".to_owned(),
        fields: vec![FieldDraft {
            id: "inner".to_owned(),
            fields: vec![FieldDraft::plain("deeper")],
            ..FieldDraft::default()
        }],
        ..FieldDraft::default()
    };
    let mut unknown_language = FieldDraft::plain("named");
    unknown_language.names = vec![("xx".to_owned(), "named".to_owned())];
    let cases = [
        (FieldDraft::plain("notes"), "a field id already there"),
        (FieldDraft::plain(""), "an empty id"),
        (too_deep, "fields three deep"),
        (unknown_language, "a spoken name in a language not set"),
    ];
    for (field, why) in cases {
        let problems = run.dictation.check_field(&field);
        assert!(!problems.is_empty(), "{why}: problems listed");
        let step = run.step(&Command::AddField { field });
        assert_eq!(step.answer, Answer::Refused(Refused::BadField), "{why}");
        assert!(step.events.is_empty() && step.wishes.is_empty(), "{why}");
    }
    assert_eq!(
        run.dictation.check_field(&FieldDraft::plain("notes")),
        [SettingsProblem::Duplicate {
            what: "field id",
            position: 7,
        }]
    );
    assert!(
        run.dictation
            .check_field(&FieldDraft::plain("fresh"))
            .is_empty()
    );
    assert_eq!(run.dictation.settings(), &settings_before);
    assert_eq!(run.dictation.events().len(), seq);
}

// covers: REQ-LAYOUT-001, REQ-AGAIN-001
#[test]
fn a_journal_with_both_reads_back_and_rebuilds_to_the_same_layout() {
    let mut run = Run::new("journal", |_| {});
    run.say(0, "no water seen");
    run.step(&Command::PlaceAgain);
    run.step(&Command::AddField {
        field: FieldDraft {
            id: "parts".to_owned(),
            fields: vec![FieldDraft::plain("part")],
            words: vec!["bolt".to_owned()],
            ..FieldDraft::default()
        },
    });
    let bytes = run.dictation.encoded();
    let events = decode_events(bytes.bytes()).expect("the journal reads back");
    assert_eq!(events.as_slice(), run.dictation.events());
    let (rebuilt, _) = Dictation::rebuild(events, TimeMs(run.now + 10)).expect("a rebuild");
    assert_eq!(rebuilt.settings(), run.dictation.settings());
    assert_eq!(
        rebuilt
            .settings()
            .layout()
            .words_of(&FieldId("parts".to_owned())),
        ["bolt".to_owned()]
    );
}
