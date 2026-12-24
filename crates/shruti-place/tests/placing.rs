//! shruti-place against the core: rule placements and anchored values must always pass the
//! core's checks, put words where the rules say, and never make a word.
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
#![allow(clippy::wildcard_enum_match_arm, clippy::too_many_lines)]

use shruti_core::*;
use shruti_place::*;

const SECOND: usize = 16_000;

fn settings() -> Settings {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("cloud")],
        layout: LayoutDraft {
            fields: vec![
                FieldDraft::plain("comments"),
                FieldDraft::plain("conclusion"),
                FieldDraft::alone("side"),
            ],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).unwrap()
}

fn description(settings: &Settings) -> Description {
    let draft = DescriptionDraft {
        fields: vec![
            FieldDescription {
                id: "comments".to_owned(),
                title: "Comments".to_owned(),
                other_names: vec!["what we see".to_owned()],
                terms: vec!["water".to_owned(), "dust".to_owned()],
            },
            FieldDescription {
                id: "conclusion".to_owned(),
                title: "Conclusion".to_owned(),
                other_names: vec![],
                terms: vec!["likely".to_owned(), "in summary".to_owned()],
            },
        ],
    };
    Description::check(&draft, settings).unwrap()
}

/// A dictation that has heard `texts`, one part each, and the wish of its last placement.
fn heard(texts: &[&str]) -> (Dictation, Option<WishId>) {
    let (mut dictation, _) = Dictation::start(settings(), TimeMs(0));
    let mut place = None;
    for (number, text) in texts.iter().enumerate() {
        let part = PartNo(number as u32);
        let start = SampleOffset(number as u64 * 100_000);
        let pcm = vec![1_i16; SECOND];
        let at = TimeMs(number as u64 * 1_000);
        let frame = Frame {
            part,
            part_start: start,
            offset: Samples(0),
            pcm,
        };
        dictation.step(at, &Command::Sound(frame));
        let cut = Command::Cut {
            part,
            part_start: start,
            length: Samples(SECOND as u64),
        };
        let step = dictation.step(at, &cut);
        for wish in step.wishes {
            if let Wish::Hear(hear) = wish {
                let answer = WishAnswer::Heard {
                    text: Spoken::new((*text).to_owned()),
                    confidence: None,
                };
                let result = dictation.step(
                    at,
                    &Command::Result {
                        wish: hear.id,
                        answer,
                    },
                );
                place = place_wish(&result).or(place);
            }
        }
    }
    (dictation, place)
}

fn place_wish(step: &Step) -> Option<WishId> {
    step.wishes.iter().find_map(|wish| match wish {
        Wish::Place(place) => Some(place.id),
        _ => None,
    })
}

/// Sends a proposal; returns the step.
fn propose(dictation: &mut Dictation, wish: WishId, proposal: Proposal) -> Step {
    dictation.step(
        TimeMs(60_000),
        &Command::Result {
            wish,
            answer: WishAnswer::Placed(proposal),
        },
    )
}

/// The text of every item by field, in item order.
fn texts_by_field(dictation: &Dictation) -> Vec<(String, String)> {
    dictation
        .board()
        .items
        .iter()
        .map(|item| {
            let field = match &item.place {
                Place::Field { field, .. } => field.0.clone(),
                Place::NotPlaced => "not placed".to_owned(),
            };
            (field, item.text.as_str().to_owned())
        })
        .collect()
}

fn refusals(step: &Step) -> Vec<Failure> {
    step.failures
        .iter()
        .copied()
        .filter(|f| matches!(f, Failure::PlacementRefused { .. }))
        .collect()
}

// covers: REQ-PLACE-001
#[test]
fn a_spoken_heading_sends_the_words_after_it_to_its_field() {
    let (mut dictation, wish) = heard(&["Conclusion.", "it is a dent."]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    assert_eq!(
        texts_by_field(&dictation),
        [
            ("not placed".to_owned(), "Conclusion.".to_owned()),
            ("conclusion".to_owned(), "it is a dent.".to_owned())
        ]
    );
}

// covers: REQ-PLACE-001
#[test]
fn terms_choose_the_field_and_a_tie_goes_to_the_first_on_the_page() {
    let (mut dictation, wish) =
        heard(&["there is no water.", "likely normal. a dust, likely normal"]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    let fields: Vec<String> = texts_by_field(&dictation)
        .into_iter()
        .map(|(field, _)| field)
        .collect();
    assert_eq!(fields, ["comments", "conclusion", "comments"]);
}

// covers: REQ-PLACE-001
#[test]
fn without_heading_term_or_cursor_words_are_not_placed() {
    let (mut dictation, wish) = heard(&["the weather is fine"]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty());
    assert_eq!(
        texts_by_field(&dictation),
        [("not placed".to_owned(), "the weather is fine".to_owned())]
    );
}

// covers: REQ-PLACE-001
#[test]
fn the_cursor_takes_what_fits_nowhere_and_asks_to_confirm() {
    let (mut dictation, _) = heard(&[]);
    let focus = Focus {
        field: Some(FieldId("comments".to_owned())),
        row: 0,
        only: false,
    };
    dictation.step(TimeMs(1), &Command::Focus(focus));
    let (mut dictation, wish) = {
        let mut dictation = dictation;
        let pcm = vec![1_i16; SECOND];
        let frame = Frame {
            part: PartNo(0),
            part_start: SampleOffset(0),
            offset: Samples(0),
            pcm,
        };
        dictation.step(TimeMs(2), &Command::Sound(frame));
        let cut = Command::Cut {
            part: PartNo(0),
            part_start: SampleOffset(0),
            length: Samples(SECOND as u64),
        };
        let step = dictation.step(TimeMs(2), &cut);
        let Some(Wish::Hear(hear)) = step.wishes.into_iter().next() else {
            panic!("no hearing")
        };
        let answer = WishAnswer::Heard {
            text: Spoken::new("the weather is fine".to_owned()),
            confidence: None,
        };
        let result = dictation.step(
            TimeMs(3),
            &Command::Result {
                wish: hear.id,
                answer,
            },
        );
        let wish = place_wish(&result);
        (dictation, wish)
    };
    let placer = RulePlacer::new(description(dictation.settings()));
    {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    let item = dictation.board().items.iter().next().unwrap().clone();
    assert_eq!(
        item.place,
        Place::Field {
            field: FieldId("comments".to_owned()),
            row: 0
        }
    );
    assert_eq!(item.certainty, Certainty::ToConfirm);
}

// covers: REQ-PLACE-002
#[test]
fn a_models_values_are_found_in_the_heard_words_or_dropped() {
    let (mut dictation, wish) = heard(&["there is no water. it is likely normal"]);
    let values = vec![
        Value {
            field: FieldId("comments".to_owned()),
            row: 0,
            text: "no water".to_owned(),
            unsure: false,
        },
        Value {
            field: FieldId("conclusion".to_owned()),
            row: 0,
            text: "Likely normal".to_owned(),
            unsure: true,
        },
        Value {
            field: FieldId("conclusion".to_owned()),
            row: 0,
            text: "malignant".to_owned(),
            unsure: false,
        },
    ];
    let anchored = anchor(dictation.board(), &values);
    assert_eq!(
        anchored.dropped,
        vec![2],
        "a value not heard is dropped, never written"
    );
    let step = propose(&mut dictation, wish.unwrap(), anchored.proposal);
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    let texts = texts_by_field(&dictation);
    assert!(
        texts.contains(&("comments".to_owned(), "no water.".to_owned())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&("conclusion".to_owned(), "likely normal".to_owned())),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|(field, _)| field == "not placed"),
        "the rest is shown, not lost"
    );
}

// covers: REQ-PLACE-002
#[test]
fn a_value_that_splits_a_decisive_word_is_refused_by_the_core() {
    let (mut dictation, wish) = heard(&["there is no water"]);
    let values = vec![Value {
        field: FieldId("comments".to_owned()),
        row: 0,
        text: "water".to_owned(),
        unsure: false,
    }];
    let step = {
        let proposal = anchor(dictation.board(), &values).proposal;
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert_eq!(
        refusals(&step),
        [Failure::PlacementRefused {
            why: PlacementFault::SplitsDecisive
        }]
    );
}

// covers: REQ-PLACE-003
#[test]
fn descriptions_of_fields_the_layout_lacks_are_refused() {
    let settings = settings();
    let draft = DescriptionDraft {
        fields: vec![
            FieldDescription {
                id: "nowhere".to_owned(),
                ..FieldDescription::default()
            },
            FieldDescription {
                id: "comments".to_owned(),
                ..FieldDescription::default()
            },
            FieldDescription {
                id: "comments".to_owned(),
                ..FieldDescription::default()
            },
        ],
    };
    let problems = Description::check(&draft, &settings).unwrap_err();
    assert!(problems.contains(&DescriptionProblem::UnknownField { position: 0 }));
    assert!(problems.contains(&DescriptionProblem::Duplicate { position: 2 }));
}

/// A small seeded random source.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

// covers: REQ-PLACE-004
#[test]
fn the_core_takes_every_rule_placement_of_random_dictations() {
    let words = [
        "the",
        "left",
        "no",
        "water",
        "dust",
        "likely",
        "Comments.",
        "Conclusion.",
        "dent.",
        "12",
        "mm",
        "is",
    ];
    for seed in 0..300 {
        let mut rng = Rng(seed);
        let parts = 1 + rng.next() % 4;
        let texts: Vec<String> = (0..parts)
            .map(|_| {
                (0..1 + rng.next() % 8)
                    .map(|_| words[(rng.next() % 12) as usize])
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let (mut dictation, wish) = heard(&refs);
        let Some(wish) = wish else { continue };
        let placer = RulePlacer::new(description(dictation.settings()));
        let step = {
            let proposal = placer.propose(&dictation);
            propose(&mut dictation, wish, proposal)
        };
        assert!(
            refusals(&step).is_empty(),
            "seed {seed}: {texts:?} {:?}",
            step.failures
        );
        assert!(
            !step
                .failures
                .iter()
                .any(|f| matches!(f, Failure::WordsNotCovered { .. })),
            "seed {seed}"
        );
        let tally = dictation.tally().unwrap();
        assert_eq!(tally.not_placed, 0, "seed {seed}: every word has an item");
    }
}
