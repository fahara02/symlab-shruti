//! One sentence or two: the joining rule read from each language's grammar, on words a person
//! typed and words said after them, and on two parts the recogniser cut apart.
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
    clippy::field_reassign_with_default,
    clippy::cognitive_complexity,
    clippy::too_many_lines
)]

use shruti_core::*;

fn language(code: &str) -> Language {
    let script = match code {
        "bn" => Script::Bengali,
        _ => Script::Latin,
    };
    let mut language = LanguageDraft::new(code, &[script]);
    language.units = vec![("millimetres".to_owned(), "mm".to_owned())];
    if code == "en" {
        language.patterns = vec![CommandPattern {
            command: VoiceCommand::CorrectLast,
            prefix: "no".to_owned(),
            middle: String::new(),
        }];
    }
    let mut draft = SettingsDraft::default();
    draft.language = code.to_owned();
    draft.languages = vec![language];
    draft.recognisers = vec![RecogniserDraft::new("local")];
    draft.layout.fields = vec![FieldDraft::plain("notes")];
    let settings = Settings::check(&draft).expect("valid settings");
    settings.language(code).unwrap().clone()
}

/// Two parts, the second's first letter as written and in small letters where the case says so.
fn parts(code: &str, left: &str, right: &str) -> Joint {
    let cased = left.chars().any(char::is_uppercase) || right.chars().any(char::is_uppercase);
    language(code).joint(
        left,
        right,
        Evidence {
            cased,
            paused: None,
        },
    )
}

fn small_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

fn capital_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

const ONE_PART_CASES: [(&str, &str); 7] = [
    ("Crack in the left", "Window."),
    ("There is no", "Crack."),
    ("No visible", "Crack."),
    ("Crack", "Of the left window."),
    ("The crack measures", "12 mm."),
    ("Frames are clean and", "The door is new."),
    ("Crack in the right lower", "Pane is seen."),
];

const TWO_PART_CASES: [(&str, &str); 16] = [
    ("Crack in the right lower", "The left window is clean."),
    ("Crack in the left", "Small scratch on the right door."),
    ("Crack in the left", "No scratch on the right."),
    ("The door is new", "In the right window a crack is seen."),
    ("The windows are clean", "And the door is new."),
    ("No large crack", "Small scratch on the left door."),
    ("Guarantee? No", "Crack in the door."),
    ("Guarantee: no", "Crack in the door."),
    ("Repaired - no", "Crack in the door."),
    ("Earlier repair no", "Crack in the door."),
    ("Type A", "Door is new."),
    ("Window broken in the left", "No, right."),
    ("Door is new", "there is no crack."),
    ("A crack in the left lower", "The right frame is loose."),
    ("Alarm - no", "Water on the floor."),
    ("Pets: none", "Water on the floor."),
];

// covers: REQ-JOIN-002, REQ-JOIN-004
#[test]
fn a_part_that_cannot_end_or_a_part_that_cannot_begin_joins() {
    for (left, right) in ONE_PART_CASES {
        let joint = parts("en", left, right);
        assert_eq!(joint.join, Join::One, "{left} | {right}: {joint:?}");
    }
    // A real continuation in small letters, from a recogniser that writes capitals.
    let joint = parts("en", "A crack in the left lower", "lobe is clear.");
    assert_eq!(joint.join, Join::One, "{joint:?}");
}

// covers: REQ-JOIN-002, REQ-JOIN-004
#[test]
fn two_sentences_cut_between_parts_stay_two() {
    for (left, right) in TWO_PART_CASES {
        let joint = parts("en", left, right);
        assert_eq!(joint.join, Join::Two, "{left} | {right}: {joint:?}");
    }
}

// covers: REQ-JOIN-002
#[test]
fn a_small_first_letter_changes_nothing_where_the_words_decide() {
    for (left, right) in ONE_PART_CASES {
        let joint = parts("en", left, &small_first(right));
        assert_eq!(joint.join, Join::One, "{left} | {right}: {joint:?}");
    }
    for (left, right) in TWO_PART_CASES {
        let joint = parts("en", left, &small_first(right));
        assert_eq!(joint.join, Join::Two, "{left} | small {right}: {joint:?}");
    }
}

// covers: REQ-JOIN-004
#[test]
fn no_ordinary_case_is_left_undecided() {
    let all = ONE_PART_CASES.iter().chain(TWO_PART_CASES.iter());
    for (left, right) in all {
        for right in [right.to_string(), small_first(right)] {
            assert_ne!(
                parts("en", left, &right).join,
                Join::Unsure,
                "{left} | {right}"
            );
            let typed = language("en").after_typed(left, &right);
            assert_ne!(typed.joint.join, Join::Unsure, "{left} | {right}");
        }
    }
}

// covers: REQ-JOIN-004
#[test]
fn a_pause_only_adds_doubt_where_the_words_are_weak_evidence() {
    let en = language("en");
    let weak = en.joint(
        "Crack in the left",
        "Window.",
        Evidence {
            cased: true,
            paused: Some(true),
        },
    );
    assert_eq!(weak.join, Join::Unsure);
    assert_eq!(weak.reason, JoinReason::PauseAgainstText);
    let strong = en.joint(
        "There is no",
        "Crack.",
        Evidence {
            cased: true,
            paused: Some(true),
        },
    );
    assert_eq!(
        strong.join,
        Join::One,
        "a word that cannot end outweighs a pause"
    );
    let two = en.joint(
        "The door is new",
        "The window is clean.",
        Evidence {
            cased: true,
            paused: Some(false),
        },
    );
    assert_eq!(two.join, Join::Two, "no pause never joins");
}

fn typed(code: &str, typed: &str, said: &str) -> AfterTyped {
    language(code).after_typed(typed, said)
}

/// Every shape with the typed words ending with and without a space, and the said words with a
/// capital and a small first letter.
fn typed_shapes(code: &str, typed_words: &str, said: &str, expected: Join) {
    for typed_words in [typed_words.to_owned(), format!("{typed_words} ")] {
        for said in [capital_first(said), small_first(said)] {
            let after = typed(code, &typed_words, &said);
            assert_eq!(
                after.joint.join, expected,
                "typed {typed_words:?} said {said:?}: {after:?}"
            );
        }
    }
}

// covers: REQ-JOIN-001, REQ-JOIN-003
#[test]
fn a_typed_denial_that_stands_alone_gets_a_stop_before_a_said_finding() {
    // a) a complete denial, then a new statement of size, thing and place.
    typed_shapes(
        "en",
        "No broken glass",
        "Small crack in the left window.",
        Join::Two,
    );
    typed_shapes("en", "No crack", "small chip in the left pane", Join::Two);
    typed_shapes("en", "No", "small chip in the left pane", Join::Two);
    typed_shapes(
        "en",
        "No large crack",
        "Small scratch on the left door.",
        Join::Two,
    );
    // b) a label, a mark and a yes or no, then something else.
    for label in ["Alarm - no", "Pets: none", "Paid? No", "Alarm -no"] {
        typed_shapes("en", label, "Water on the floor.", Join::Two);
    }
    // c) a denial with its verb.
    typed_shapes(
        "en",
        "No crack is seen",
        "Small chip in the left pane.",
        Join::Two,
    );
    typed_shapes(
        "en",
        "The frame is not loose",
        "Small chip in the left pane.",
        Join::Two,
    );
    let after = typed("en", "No crack", "Small chip in the left pane.");
    assert_eq!(after.between.as_deref(), Some(". "));
    let after = typed("en", "No crack.", "Small chip in the left pane.");
    assert_eq!(after.between.as_deref(), Some(" "), "no second stop");
}

// covers: REQ-JOIN-001, REQ-JOIN-003
#[test]
fn a_typed_denial_that_needs_its_object_is_one_sentence_with_the_said_words() {
    // d) an incomplete denial, then its object.
    for denial in ["There is no", "Not", "No sign of", "The lamp is not"] {
        typed_shapes("en", denial, "broken glass in the hall.", Join::One);
    }
    // e) a stop the recogniser or the person put inside a denial.
    let after = typed("en", "There is no.", "Broken glass.");
    assert_eq!(after.joint.join, Join::One);
    assert_eq!(after.between.as_deref(), Some(" "));
}

// covers: REQ-JOIN-001, REQ-JOIN-003, REQ-JOIN-006
#[test]
fn in_bangla_the_typed_part_joins_only_where_it_cannot_end() {
    typed_shapes("bn", "ঘরে কোনো", "শব্দ নেই।", Join::One);
    typed_shapes("bn", "বাম জানালায়", "কোনো দাগ নেই।", Join::One);
    typed_shapes("bn", "জানালা পরিষ্কার", "দরজা ঠিক আছে।", Join::Two);
    typed_shapes("bn", "না", "বাম জানালায় ছোট দাগ আছে।", Join::Two);
    typed_shapes("bn", "নেই", "বাম জানালায় ছোট দাগ আছে।", Join::Two);
    let after = typed("bn", "জানালা পরিষ্কার", "দরজা ঠিক আছে।");
    assert_eq!(after.between.as_deref(), Some("। "));
    // A danda the recogniser wrote after a determiner is not believed.
    let joint = parts("bn", "ঘরে কোনো।", "শব্দ নেই।");
    assert_eq!(joint.join, Join::One);
}

// covers: REQ-JOIN-002, REQ-JOIN-006
#[test]
fn bangla_parts_join_by_words_without_capitals() {
    assert_eq!(parts("bn", "বাম জানালায়", "ফাটল আছে।").join, Join::One);
    assert_eq!(parts("bn", "জানালা পরিষ্কার", "দরজা ঠিক আছে।").join, Join::Two);
    assert_eq!(parts("bn", "দরজায় দাগ আছে", "না, ডান।").join, Join::Two);
    assert_eq!(parts("bn", "দরজায় দাগ আছে", "জানালা পরিষ্কার।").join, Join::Two);
}

// covers: REQ-JOIN-006
#[test]
fn a_third_language_works_by_its_data_alone() {
    assert_eq!(
        parts("es", "Hay una grieta en la", "ventana.").join,
        Join::One
    );
    assert_eq!(parts("es", "No hay", "grietas.").join, Join::One);
    assert_eq!(
        parts("es", "Grieta", "De la ventana izquierda.").join,
        Join::One
    );
    assert_eq!(
        parts("es", "La puerta es nueva", "La ventana está limpia.").join,
        Join::Two
    );
    assert_eq!(
        parts("es", "¿Garantía? No", "Grieta en la puerta.").join,
        Join::Two
    );
    let after = typed("es", "Sin grietas", "Pequeña mancha en la ventana.");
    assert_eq!(after.joint.join, Join::Two);
    assert_eq!(after.between.as_deref(), Some(". "));
}

// covers: REQ-JOIN-006
#[test]
fn a_language_without_a_grammar_never_joins_on_words_it_cannot_read() {
    let mut draft = SettingsDraft::default();
    draft.language = "xx".to_owned();
    draft.languages = vec![LanguageDraft::new("xx", &[Script::Latin])];
    draft.recognisers = vec![RecogniserDraft::new("local")];
    draft.layout.fields = vec![FieldDraft::plain("notes")];
    let settings = Settings::check(&draft).unwrap();
    let xx = settings.language("xx").unwrap();
    assert!(xx.grammar().is_empty());
    let after = xx.after_typed("kein riss", "kleiner fleck links");
    assert_eq!(after.joint.join, Join::Two);
    assert_eq!(after.between, None, "no stop to write: an item of its own");
}

// covers: REQ-JOIN-006
#[test]
fn a_grammar_the_host_gives_is_kept_through_the_byte_form() {
    let mut draft = SettingsDraft::default();
    draft.language = "xx".to_owned();
    let mut language = LanguageDraft::new("xx", &[Script::Latin]);
    language.grammar = GrammarDraft {
        head: HeadDirection::Initial,
        words: vec![(WordClass::Determiner, vec!["kein".to_owned()])],
        case_endings: Vec::new(),
        genitive_endings: Vec::new(),
        ambiguous_endings: Vec::new(),
        stop: ".".to_owned(),
    };
    draft.languages = vec![language];
    draft.recognisers = vec![RecogniserDraft::new("local")];
    draft.layout.fields = vec![FieldDraft::plain("notes")];
    let settings = Settings::check(&draft).unwrap();
    let xx = settings.language("xx").unwrap();
    assert_eq!(
        xx.after_typed("Es gibt kein", "riss.").joint.join,
        Join::One
    );
    let mut out = Encoder::new();
    let start = out.bytes().len();
    settings.encode(&mut out);
    let bytes = out.bytes()[start..].to_vec();
    let read = Settings::decode(&mut Decoder::new(&bytes)).unwrap();
    assert_eq!(read, settings);
}

// covers: REQ-JOIN-002, REQ-JOIN-008
#[test]
fn a_noun_phrase_left_open_at_the_part_end_is_unsure_unless_word_times_decide() {
    let en = language("en");
    let open = |left: &str, right: &str, paused: Option<bool>| {
        en.joint(
            left,
            right,
            Evidence {
                cased: true,
                paused,
            },
        )
    };
    // An adposition, a determiner and one word: the next part may be its head, or may begin
    // a sentence of its own. The words cannot tell: kept apart, marked, with the reason.
    let joint = open("Water on the north", "Wall is wet.", None);
    assert_eq!(joint.join, Join::Unsure);
    assert_eq!(joint.reason, JoinReason::OpenObject);
    let joint = open("Water on the floor", "Window is cracked.", None);
    assert_eq!(joint.join, Join::Unsure, "{joint:?}");
    // Word times decide: no pause, cut mid-phrase; a pause, two sentences.
    assert_eq!(
        open("Water on the north", "Wall is wet.", Some(false)).join,
        Join::One
    );
    assert_eq!(
        open("Water on the floor", "Window is cracked.", Some(true)).join,
        Join::Two
    );
    // A new noun phrase after it is no head: a determiner, or a modifier and a noun.
    assert_eq!(
        open("Water on the north", "The wall is wet.", None).join,
        Join::Two
    );
    assert_eq!(
        open("Water on the north", "Small crack in the wall.", None).join,
        Join::Two
    );
    // A phrase not governed by an adposition is not held open by this.
    assert_eq!(
        parts("en", "There is a crack", "Window is loose.").join,
        Join::Two
    );
    // Head-final: a genitive and one plain word, then a case-marked word.
    let bn = language("bn");
    let joint = bn.joint("ঘরের উত্তর", "কোণায় ফাটল আছে।", Evidence::default());
    assert_eq!(joint.join, Join::Unsure);
    assert_eq!(joint.reason, JoinReason::OpenGenitive);
    let no_pause = Evidence {
        cased: false,
        paused: Some(false),
    };
    assert_eq!(
        bn.joint("ঘরের উত্তর", "জানালাতে ফাটল নেই।", no_pause).join,
        Join::One
    );
    assert_eq!(
        parts("bn", "ঘরের দেয়াল পরিষ্কার", "দরজায় দাগ আছে।").join,
        Join::Two
    );
    assert_eq!(parts("bn", "ঘরের দেয়াল", "দরজা ঠিক আছে।").join, Join::Two);
    // The cases that must stay two still are.
    for (left, right) in [
        ("Crack in the right lower", "The left window is clean."),
        ("Crack in the left", "Small scratch on the right door."),
    ] {
        assert_eq!(parts("en", left, right).join, Join::Two, "{left} | {right}");
    }
}

// covers: REQ-JOIN-001
#[test]
fn a_complete_denial_never_runs_into_the_next_finding_by_a_small_letter() {
    let english = language("en");
    for evidence in [
        Evidence {
            cased: true,
            paused: None,
        },
        Evidence {
            cased: true,
            paused: Some(true),
        },
        Evidence {
            cased: true,
            paused: Some(false),
        },
        Evidence {
            cased: false,
            paused: None,
        },
    ] {
        let joint = english.joint("No cracked pane", "loose frame", evidence);
        assert_eq!(joint.join, Join::Two, "{evidence:?}");
        let joint = english.joint("No cracked pane", "Edges are smooth.", evidence);
        assert_eq!(
            joint.join,
            Join::Two,
            "a phrase with its own verb: {evidence:?}"
        );
    }
    let typed = english.after_typed("No cracked pane", "loose frame in the hall.");
    assert_eq!(typed.joint.join, Join::Two);
    let typed = english.after_typed("No cracked pane", "Edges are smooth.");
    assert_eq!(typed.joint.join, Join::Two);
}
