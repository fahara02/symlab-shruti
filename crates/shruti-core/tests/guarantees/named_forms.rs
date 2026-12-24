//! Guarantee 8, No word of its own, for changes of form: "eighteen millimetres" may stand as
//! "18 mm" only through a named rule of the engine. This file attacks it with numbers, units,
//! words that are no number, forms outside their item, overlapping forms, and a rebuild.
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
#![allow(clippy::wildcard_enum_match_arm)]

#[path = "../support/mod.rs"]
mod support;

use shruti_core::*;
use support::setup::*;

/// English with number words and units, one recogniser, live words off.
fn dictation() -> Dictation {
    start_with(|draft| {
        draft.live_words = false;
        let english = &mut draft.languages[0];
        let numbers = [
            ("one", 1),
            ("five", 5),
            ("eighteen", 18),
            ("twenty", 20),
            ("hundred", 100),
        ];
        english.number_words = numbers.iter().map(|(w, v)| ((*w).to_owned(), *v)).collect();
        english.number_joiners = vec!["and".to_owned()];
        english.units = vec![("millimetres".to_owned(), "mm".to_owned())];
    })
    .0
}

/// Hears `text` as part 0 and returns the placement wish.
fn hear(dictation: &mut Dictation, text: &str) -> WishId {
    let steps = speak(dictation, 0, 0, 0, 16_000);
    let wish = hear_wishes(&steps)[0].id;
    let step = heard(dictation, 100, wish, text);
    place_wishes(&[step])[0].id
}

fn span(start: u32, end: u32) -> Span {
    Span {
        source: Source::Part(PartNo(0)),
        words: WordRange { start, end },
    }
}

fn notes(spans: Vec<Span>) -> ProposedItem {
    let place = Place::Field {
        field: FieldId("notes".to_owned()),
        row: 0,
    };
    ProposedItem {
        keep: None,
        place,
        certainty: Certainty::Certain,
        spans,
    }
}

fn place(dictation: &mut Dictation, wish: WishId, proposal: Proposal) -> Step {
    dictation.step(
        TimeMs(200),
        &Command::Result {
            wish,
            answer: WishAnswer::Placed(proposal),
        },
    )
}

fn refusal(step: &Step) -> Option<PlacementFault> {
    step.failures.iter().find_map(|failure| match failure {
        Failure::PlacementRefused { why } => Some(*why),
        _ => None,
    })
}

fn form(rule: Rule, start: u32, end: u32) -> ProposedForm {
    ProposedForm {
        item: 0,
        rule,
        span: span(start, end),
    }
}

// covers: REQ-WORD-003
#[test]
fn a_number_and_a_unit_are_written_by_their_rules_and_keep_their_words() {
    let mut dictation = dictation();
    let wish = hear(&mut dictation, "size twenty five millimetres");
    let forms = vec![form(Rule::Number, 1, 3), form(Rule::Unit, 3, 4)];
    let step = place(
        &mut dictation,
        wish,
        Proposal {
            items: vec![notes(vec![span(0, 4)])],
            forms,
        },
    );
    assert_eq!(refusal(&step), None, "{:?}", step.failures);
    let item = dictation.board().items.iter().next().unwrap().clone();
    assert_eq!(item.text.as_str(), "size 25 mm");
    assert_eq!(item.spans, vec![span(0, 4)], "the words heard stay linked");
    assert_eq!(item.forms.len(), 2);
    assert_eq!(item.forms[0].written.as_str(), "25");
    assert_eq!(
        dictation.tally().unwrap().in_fields,
        4,
        "every heard word is still counted"
    );
}

// covers: REQ-WORD-003
#[test]
fn a_rule_that_does_not_apply_refuses_the_whole_placement() {
    let mut dictation = dictation();
    let wish = hear(&mut dictation, "the left side");
    let forms = vec![form(Rule::Number, 1, 2)];
    let step = place(
        &mut dictation,
        wish,
        Proposal {
            items: vec![notes(vec![span(0, 3)])],
            forms,
        },
    );
    assert_eq!(refusal(&step), Some(PlacementFault::RuleDoesNotApply));
    assert!(
        step.events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Placed(_)))
    );
}

// covers: REQ-WORD-003
#[test]
fn forms_outside_their_item_or_over_each_other_are_refused() {
    for (forms, what) in [
        (vec![form(Rule::Number, 3, 4)], "outside the item"),
        (
            vec![ProposedForm {
                item: 7,
                rule: Rule::Number,
                span: span(1, 2),
            }],
            "no such item",
        ),
        (
            vec![form(Rule::Number, 1, 2), form(Rule::Unit, 1, 2)],
            "overlapping",
        ),
        (vec![form(Rule::Unit, 1, 1)], "empty"),
    ] {
        let mut dictation = dictation();
        let wish = hear(&mut dictation, "size eighteen millimetres wide");
        let items = vec![notes(vec![span(0, 3)]), notes(vec![span(3, 4)])];
        let step = place(&mut dictation, wish, Proposal { items, forms });
        assert_eq!(
            refusal(&step),
            Some(PlacementFault::FormOutsideItem),
            "{what}"
        );
    }
}

// covers: REQ-WORD-003
#[test]
fn a_language_without_number_words_writes_no_number() {
    let (mut dictation, _) = start_with(|draft| draft.live_words = false);
    let wish = hear(&mut dictation, "size eighteen");
    let forms = vec![form(Rule::Number, 1, 2)];
    let step = place(
        &mut dictation,
        wish,
        Proposal {
            items: vec![notes(vec![span(0, 2)])],
            forms,
        },
    );
    assert_eq!(refusal(&step), Some(PlacementFault::RuleDoesNotApply));
}

// covers: REQ-WORD-003, REQ-SAME-003
#[test]
fn forms_survive_a_rebuild_unchanged() {
    let mut dictation = dictation();
    let wish = hear(&mut dictation, "one hundred and five millimetres");
    let forms = vec![form(Rule::Number, 0, 4), form(Rule::Unit, 4, 5)];
    place(
        &mut dictation,
        wish,
        Proposal {
            items: vec![notes(vec![span(0, 5)])],
            forms,
        },
    );
    assert_eq!(
        dictation.board().items.iter().next().unwrap().text.as_str(),
        "105 mm"
    );
    let rebuilt = Durable::replay(dictation.events()).unwrap();
    assert_eq!(&rebuilt, dictation.durable());
}

// Deliberate break: in crates/shruti-core/src/placement/forms.rs, write the words as heard instead
// of the rule's result (`Spoken::new(written)` -> `Spoken::new(words.join(" "))`):
// `a_number_and_a_unit_are_written_by_their_rules_and_keep_their_words` fails.
