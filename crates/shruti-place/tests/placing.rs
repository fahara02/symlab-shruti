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
    heard_in(settings(), texts)
}

/// A dictation with these settings that has heard `texts`, one part each, and the wish of its
/// last placement.
fn heard_in(settings: Settings, texts: &[&str]) -> (Dictation, Option<WishId>) {
    let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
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
            voiced: true,
        };
        let step = dictation.step(at, &cut);
        for wish in step.wishes {
            if let Wish::Hear(hear) = wish {
                let answer = WishAnswer::Heard {
                    text: Spoken::new((*text).to_owned()),
                    confidence: None,
                    provisional: false,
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
                Place::Instruction => "instruction".to_owned(),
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
            ("instruction".to_owned(), "Conclusion.".to_owned()),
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
            voiced: true,
        };
        let step = dictation.step(TimeMs(2), &cut);
        let Some(Wish::Hear(hear)) = step.wishes.into_iter().next() else {
            panic!("no hearing")
        };
        let answer = WishAnswer::Heard {
            text: Spoken::new("the weather is fine".to_owned()),
            confidence: None,
            provisional: false,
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

/// Bangla settings: "না" is decisive.
fn bangla_settings() -> Settings {
    let mut bangla = LanguageDraft::new("bn", &[Script::Bengali]);
    bangla.decisive = vec!["না".to_owned()];
    let draft = SettingsDraft {
        language: "bn".to_owned(),
        languages: vec![bangla],
        recognisers: vec![RecogniserDraft::new("cloud")],
        layout: LayoutDraft {
            fields: vec![
                FieldDraft::plain("comments"),
                FieldDraft::plain("conclusion"),
            ],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).unwrap()
}

// covers: REQ-SENTENCE-001
#[test]
fn a_danda_ends_a_sentence_and_a_decisive_word_before_it_binds_nothing() {
    let (mut dictation, wish) = heard_in(bangla_settings(), &["ডান জানালা না। বাম জানালা ভাঙা।"]);
    let words = free_words(dictation.board());
    let split: Vec<Vec<&str>> = sentences(&words)
        .iter()
        .map(|sentence| sentence.iter().map(|word| word.normal.as_str()).collect())
        .collect();
    assert_eq!(split, [["ডান", "জানালা", "না"], ["বাম", "জানালা", "ভাঙা"]]);
    let source = words[0].source;
    let item = |field: &str, start: u32, end: u32| ProposedItem {
        keep: None,
        place: Place::Field {
            field: FieldId(field.to_owned()),
            row: 0,
        },
        certainty: Certainty::Certain,
        spans: vec![Span {
            source,
            words: WordRange { start, end },
        }],
    };
    let proposal = Proposal {
        items: vec![item("comments", 0, 3), item("conclusion", 3, 6)],
        forms: Vec::new(),
    };
    let step = propose(&mut dictation, wish.unwrap(), proposal);
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    assert_eq!(
        texts_by_field(&dictation),
        [
            ("comments".to_owned(), "ডান জানালা না।".to_owned()),
            ("conclusion".to_owned(), "বাম জানালা ভাঙা।".to_owned())
        ]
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

fn value(field: &str, text: &str) -> Value {
    Value {
        field: FieldId(field.to_owned()),
        row: 0,
        text: text.to_owned(),
        unsure: false,
    }
}

/// The text and certainty of each item a model's values became, in field order.
fn anchored_texts(
    dictation: &Dictation,
    values: &[Value],
) -> (Vec<(String, Certainty)>, Vec<usize>) {
    let anchored = anchor(dictation.board(), values);
    let texts = anchored
        .proposal
        .items
        .iter()
        .filter(|item| item.place != Place::NotPlaced)
        .map(|item| {
            let text = dictation.board().sources.text_of(&item.spans).unwrap();
            (text, item.certainty)
        })
        .collect();
    (texts, anchored.dropped)
}

// covers: REQ-PLACE-005
#[test]
fn a_sign_or_a_unit_is_part_of_the_value() {
    for (said, copied) in [
        ("the change is 5 today", "-5"),
        ("the change is -5 today", "5"),
        ("the share is 5% today", "5"),
        ("the share is 5 today", "5%"),
        ("the price is $5 today", "5"),
        ("the angle is 5° today", "5"),
        ("there is (no water", "no water"),
    ] {
        let (dictation, _) = heard(&[said]);
        let (texts, dropped) = anchored_texts(&dictation, &[value("comments", copied)]);
        assert_eq!(dropped, vec![0], "{copied:?} is not in {said:?}: {texts:?}");
    }
}

// covers: REQ-PLACE-005
#[test]
fn case_and_closing_punctuation_do_not_matter() {
    for (said, copied, found) in [
        ("there is no. water", "No", "no."),
        ("there is no water", "No.", "no"),
        ("it is Likely, normal", "likely normal!", "Likely, normal"),
    ] {
        let (dictation, _) = heard(&[said]);
        let (texts, dropped) = anchored_texts(&dictation, &[value("conclusion", copied)]);
        assert!(dropped.is_empty(), "{copied:?} in {said:?}");
        assert_eq!(texts, vec![(found.to_owned(), Certainty::Certain)]);
    }
}

// covers: REQ-PLACE-005, REQ-PLACE-002
#[test]
fn two_fields_with_opposite_signs_get_their_own_numbers() {
    let (mut dictation, wish) = heard(&["first is -5. second is 5."]);
    let values = [value("comments", "5"), value("conclusion", "-5")];
    let anchored = anchor(dictation.board(), &values);
    assert!(anchored.dropped.is_empty());
    let step = propose(&mut dictation, wish.unwrap(), anchored.proposal);
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    let texts = texts_by_field(&dictation);
    assert!(
        texts.contains(&("comments".to_owned(), "5.".to_owned())),
        "{texts:?}"
    );
    assert!(
        texts.contains(&("conclusion".to_owned(), "-5.".to_owned())),
        "{texts:?}"
    );
}

// covers: REQ-PLACE-005
#[test]
fn a_value_heard_in_more_than_one_place_is_shown_to_confirm() {
    let (dictation, _) = heard(&["left is 5. right is 5."]);
    let (texts, dropped) = anchored_texts(&dictation, &[value("comments", "5")]);
    assert!(dropped.is_empty());
    assert_eq!(
        texts,
        vec![("5.".to_owned(), Certainty::ToConfirm)],
        "never picked silently"
    );
    let (texts, _) = anchored_texts(
        &dictation,
        &[value("comments", "5"), value("conclusion", "5")],
    );
    assert_eq!(
        texts,
        vec![
            ("5.".to_owned(), Certainty::ToConfirm),
            ("5.".to_owned(), Certainty::Certain)
        ],
        "once the first is taken, the second is the only one left"
    );
}

// Deliberate break: in crates/shruti-place/src/anchor.rs, `strict_form` returning
// `shruti_core::normal_form(word)`: `a_sign_or_a_unit_is_part_of_the_value` fails ("-5" anchors
// to "5").

// covers: REQ-JOIN-007
#[test]
fn a_part_that_goes_on_the_sentence_before_is_placed_with_it() {
    // "lobe" holds no term: cut off at the part's end it would go nowhere.
    let (mut dictation, wish) = heard(&["Water in the left lower", "lobe is clear."]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    assert_eq!(
        texts_by_field(&dictation),
        [(
            "comments".to_owned(),
            "Water in the left lower lobe is clear.".to_owned()
        )]
    );
}

// covers: REQ-JOIN-007
#[test]
fn a_new_sentence_after_a_part_without_its_stop_is_an_item_of_its_own() {
    let (mut dictation, wish) = heard(&[
        "Comments.",
        "A crack in the left lower",
        "The right frame is loose.",
    ]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    assert_eq!(
        texts_by_field(&dictation),
        [
            ("instruction".to_owned(), "Comments.".to_owned()),
            (
                "comments".to_owned(),
                "A crack in the left lower".to_owned()
            ),
            (
                "comments".to_owned(),
                "The right frame is loose.".to_owned()
            ),
        ],
        "never one sentence"
    );
}

// covers: REQ-JOIN-003, REQ-JOIN-007
#[test]
fn a_stop_the_recogniser_wrote_inside_a_denial_does_not_cut_it() {
    let (mut dictation, wish) = heard(&["There is no. Water."]);
    let placer = RulePlacer::new(description(dictation.settings()));
    let step = {
        let proposal = placer.propose(&dictation);
        propose(&mut dictation, wish.unwrap(), proposal)
    };
    assert!(refusals(&step).is_empty(), "{:?}", step.failures);
    assert_eq!(
        texts_by_field(&dictation),
        [("comments".to_owned(), "There is no. Water.".to_owned())],
        "one denial, in the field its term names"
    );
}
