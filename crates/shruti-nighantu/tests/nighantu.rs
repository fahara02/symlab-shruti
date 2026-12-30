//! The term matcher: words and their places, each layer, multi-word terms, overlaps, the
//! choice, the limits, determinism and the work done.
#![allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use shruti_nighantu::{
    FindSettings, Kind, Layers, Lexicon, MAX_ALIASES, MAX_TERM_CHARS, MAX_TERMS, MAX_TEXT_WORDS,
    NighantuError, Proposal, Term, sound_key, transliterate,
};

fn term(id: &str, text: &str, aliases: &[&str]) -> Term {
    Term {
        id: id.to_owned(),
        text: text.to_owned(),
        aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        prior: 0,
    }
}

fn terms() -> Vec<Term> {
    vec![
        term("city-dhaka", "Dhaka", &[]),
        term("city-chattogram", "Chattogram", &["Chittagong"]),
        term("city-sylhet", "Sylhet", &[]),
        term("city-new-york", "New York", &[]),
        term("city-york", "York", &[]),
        term("part-turbine-7", "Turbine-7", &[]),
        term("part-gearbox", "Gearbox", &[]),
        term("part-flywheel", "Flywheel", &[]),
        term("person-rahim", "Rahim Uddin", &["রহিম উদ্দিন"]),
        term("person-karim", "Karim", &[]),
        term("person-kareem", "Kareem", &[]),
        term("product-brightline", "Brightline Pro", &[]),
        term("product-axo", "Axo", &[]),
    ]
}

fn lexicon() -> Lexicon {
    Lexicon::new(&terms()).unwrap()
}

fn find(text: &str) -> Vec<Proposal> {
    lexicon().find(text, &FindSettings::new()).unwrap()
}

/// A proposal as (span, heard, term id, score, kind).
type Brief = ((usize, usize), String, String, u16, Kind);

/// Each proposal in brief.
fn brief(proposals: &[Proposal]) -> Vec<Brief> {
    proposals
        .iter()
        .map(|p| {
            (
                p.span,
                p.heard.clone(),
                p.term_id.clone(),
                p.score_permille,
                p.kind,
            )
        })
        .collect()
}

fn one(span: (usize, usize), heard: &str, id: &str, (score, kind): (u16, Kind)) -> Vec<Brief> {
    vec![(span, heard.to_owned(), id.to_owned(), score, kind)]
}

fn edit(distance: u8) -> Kind {
    Kind::Edit { distance }
}

// covers: REQ-NIGHANTU-001
#[test]
fn spans_point_into_the_text_as_given_and_the_text_is_never_changed() {
    let text = "Check Turbine-7 today";
    let found = find(text);
    assert_eq!(
        brief(&found),
        one((6, 15), "Turbine-7", "part-turbine-7", (1000, Kind::Exact))
    );
    assert_eq!(found[0].matched, "Turbine-7");
    assert_eq!(found[0].term_text, "Turbine-7");
    // Places count characters, not bytes: Bengali letters before a term move it by one each.
    let found = find("আমি Gearbox");
    assert_eq!(
        brief(&found),
        one((4, 11), "Gearbox", "part-gearbox", (1000, Kind::Exact))
    );
    // Punctuation splits words but stays out of the span.
    let found = find("(Dhaka), then");
    assert_eq!(
        brief(&found),
        one((1, 6), "Dhaka", "city-dhaka", (1000, Kind::Exact))
    );
    // Nothing to find, nothing proposed.
    assert!(find("").is_empty());
    assert!(find("the weather is calm").is_empty());
}

// covers: REQ-NIGHANTU-002
#[test]
fn exact_and_folded_matches() {
    assert_eq!(
        brief(&find("we flew to DHAKA and newyork")),
        vec![
            (
                (11, 16),
                "DHAKA".to_owned(),
                "city-dhaka".to_owned(),
                950,
                Kind::Folded
            ),
            (
                (21, 28),
                "newyork".to_owned(),
                "city-new-york".to_owned(),
                950,
                Kind::Folded
            ),
        ]
    );
    assert_eq!(
        brief(&find("turbine-7")),
        one((0, 9), "turbine-7", "part-turbine-7", (950, Kind::Folded))
    );
    assert_eq!(
        brief(&find("Dhākä")),
        one((0, 5), "Dhākä", "city-dhaka", (950, Kind::Folded))
    );
    // Bengali: a zero-width joiner and the two spellings of a nukta letter are the same word.
    let bengali = Lexicon::new(&[term("place-bari", "বা\u{09DC}ি", &[])]).unwrap();
    let found = bengali.find("বাড\u{09BC}ি", &FindSettings::new()).unwrap();
    assert_eq!(found[0].kind, Kind::Exact);
    let found = bengali
        .find("বা\u{200C}\u{09DC}ি", &FindSettings::new())
        .unwrap();
    assert_eq!(found[0].kind, Kind::Exact);
    assert_eq!(found[0].span, (0, 5));
    // Bengali digits are ASCII ones once folded.
    let found = find("turbine ৭");
    assert_eq!(
        brief(&found),
        one((0, 9), "turbine ৭", "part-turbine-7", (950, Kind::Folded))
    );
}

// covers: REQ-NIGHANTU-003
#[test]
fn edit_matches_within_a_threshold_by_length() {
    assert_eq!(
        brief(&find("gearbx")),
        one((0, 6), "gearbx", "part-gearbox", (758, edit(1)))
    );
    // An adjacent transposition is one edit.
    assert_eq!(
        brief(&find("gaerbox")),
        one((0, 7), "gaerbox", "part-gearbox", (758, edit(1)))
    );
    assert_eq!(
        brief(&find("flywhel")),
        one((0, 7), "flywhel", "part-flywheel", (775, edit(1)))
    );
    assert_eq!(
        brief(&find("Dhaks")),
        one((0, 5), "Dhaks", "city-dhaka", (700, edit(1)))
    );
    let edit_only = FindSettings {
        layers: Layers {
            exact: false,
            folded: false,
            edit: true,
            phonetic: false,
            transliterated: false,
        },
        ..FindSettings::new()
    };
    let lexicon = lexicon();
    // Four units: one edit.
    let found = lexicon.find("Yolk", &edit_only).unwrap();
    assert_eq!(
        brief(&found),
        one((0, 4), "Yolk", "city-york", (650, edit(1)))
    );
    // Below four units, no edit at all; two edits in six units is too many.
    assert!(lexicon.find("Axe", &edit_only).unwrap().is_empty());
    assert_eq!(lexicon.find("Sylhte xx", &edit_only).unwrap().len(), 1);
    assert!(lexicon.find("Silet", &edit_only).unwrap().is_empty());
    // Two edits from seven units on.
    let found = lexicon.find("Chotogram", &edit_only).unwrap();
    assert_eq!(
        brief(&found),
        one((0, 9), "Chotogram", "city-chattogram", (700, edit(2)))
    );
    // A Bengali vowel sign is part of its letter's unit: `কা` for `খ` is one edit, not two.
    let bengali = Lexicon::new(&[term("city-kolkata-bn", "কলকাতা", &[])]).unwrap();
    let found = bengali.find("কলখতা", &edit_only).unwrap();
    assert_eq!(
        brief(&found),
        one((0, 5), "কলখতা", "city-kolkata-bn", (650, edit(1)))
    );
}

// covers: REQ-NIGHANTU-004
#[test]
fn phonetic_matches_by_the_sound_key() {
    assert_eq!(sound_key("Dhaka"), "DK");
    assert_eq!(sound_key("Dakha"), "DK");
    assert_eq!(sound_key("turbine-7"), "TRBN7");
    assert_eq!(sound_key("Sylhet"), "SLT");
    assert_eq!(sound_key("Philip"), "FLP");
    assert_eq!(sound_key("Vikram"), sound_key("Bikram"));
    assert_eq!(sound_key("Hasan"), "HSN");
    assert_eq!(sound_key("Aziz"), "AJ");
    assert_eq!(sound_key("Gearbox"), "GRBKS");
    assert_eq!(sound_key("Cecil"), "SL");
    assert_eq!(
        brief(&find("Silet")),
        one((0, 5), "Silet", "city-sylhet", (600, Kind::Phonetic))
    );
    assert_eq!(
        brief(&find("Raheem Udin")),
        one(
            (0, 11),
            "Raheem Udin",
            "person-rahim",
            (650, Kind::Phonetic)
        )
    );
    // Equal scores: an edit match ranks before a phonetic one.
    assert_eq!(
        brief(&find("Chotogram")),
        one((0, 9), "Chotogram", "city-chattogram", (700, edit(2)))
    );
}

// covers: REQ-NIGHANTU-005
#[test]
fn bengali_and_latin_match_through_the_transliteration() {
    assert_eq!(transliterate("ঢাকা"), "dhaka");
    assert_eq!(transliterate("কলম"), "klm");
    assert_eq!(transliterate("বাড\u{09BC}ি"), "bari");
    assert_eq!(transliterate("ব্যাংক"), "byangk");
    assert_eq!(transliterate("চট্টগ্রাম"), "chttgram");
    assert_eq!(transliterate("turbine ৭"), "turbine ৭");
    assert_eq!(sound_key("ঢাকা"), "DK");
    assert_eq!(sound_key("সিলেট"), "SLT");
    assert_eq!(sound_key("ব্যাংক"), sound_key("bank"));
    let found = find("আমি ঢাকা যাব");
    assert_eq!(
        brief(&found),
        one((4, 8), "ঢাকা", "city-dhaka", (900, Kind::Transliterated))
    );
    assert_eq!(
        brief(&find("সিলেট")),
        one((0, 5), "সিলেট", "city-sylhet", (600, Kind::Transliterated))
    );
    let bengali = Lexicon::new(&[term("city-ctg", "চট্টগ্রাম", &[])]).unwrap();
    let found = bengali.find("chottogram", &FindSettings::new()).unwrap();
    assert_eq!(
        brief(&found),
        one(
            (0, 10),
            "chottogram",
            "city-ctg",
            (650, Kind::Transliterated)
        )
    );
    // An alias in Bengali letters is matched as written.
    let found = find("রহিম উদ্দিন");
    assert_eq!(found[0].kind, Kind::Exact);
    assert_eq!(found[0].matched, "রহিম উদ্দিন");
    assert_eq!(found[0].term_text, "Rahim Uddin");
}

// covers: REQ-NIGHANTU-006
#[test]
fn multi_word_terms_match_over_word_sequences() {
    assert_eq!(
        brief(&find("try the bright line pro")),
        one(
            (8, 23),
            "bright line pro",
            "product-brightline",
            (950, Kind::Folded)
        )
    );
    assert_eq!(
        brief(&find("new yrok")),
        one((0, 8), "new yrok", "city-new-york", (758, edit(1)))
    );
    assert_eq!(
        brief(&find("Rahim Uddin")),
        one((0, 11), "Rahim Uddin", "person-rahim", (1000, Kind::Exact))
    );
    // A term heard as one word, and one word heard as two.
    assert_eq!(
        brief(&find("Brightlinepro")),
        one(
            (0, 13),
            "Brightlinepro",
            "product-brightline",
            (950, Kind::Folded)
        )
    );
    assert_eq!(
        brief(&find("gear box")),
        one((0, 8), "gear box", "part-gearbox", (950, Kind::Folded))
    );
}

// covers: REQ-NIGHANTU-007
#[test]
fn overlaps_are_settled_by_score_then_length_then_place() {
    // Equal scores: the longer span wins.
    assert_eq!(
        brief(&find("new york")),
        one((0, 8), "new york", "city-new-york", (950, Kind::Folded))
    );
    assert_eq!(
        brief(&find("New York")),
        one((0, 8), "New York", "city-new-york", (1000, Kind::Exact))
    );
    // A better score wins over a longer span.
    assert_eq!(
        brief(&find("new York")),
        one((4, 8), "York", "city-york", (1000, Kind::Exact))
    );
    // Several candidates for one span: best first, the next ones kept.
    let found = find("Karem");
    assert_eq!(
        brief(&found),
        one((0, 5), "Karem", "person-kareem", (734, edit(1)))
    );
    assert_eq!(found[0].others.len(), 1);
    assert_eq!(found[0].others[0].term_id, "person-karim");
    assert_eq!(
        (found[0].others[0].score_permille, found[0].others[0].kind),
        (700, edit(1))
    );
    let lexicon = lexicon();
    let none = FindSettings {
        max_others: 0,
        ..FindSettings::new()
    };
    assert!(lexicon.find("Karem", &none).unwrap()[0].others.is_empty());
    // At most max_proposals spans, chosen by score then length, given in the order of the text.
    let two = FindSettings {
        max_proposals: 2,
        ..FindSettings::new()
    };
    let found = lexicon.find("Dhaka Sylhet Gearbox", &two).unwrap();
    let ids: Vec<&str> = found.iter().map(|p| p.term_id.as_str()).collect();
    assert_eq!(ids, ["city-sylhet", "part-gearbox"]);
    // Scores below the minimum are dropped; a layer turned off is not compared.
    let strict = FindSettings {
        min_score_permille: 601,
        ..FindSettings::new()
    };
    assert!(lexicon.find("Silet", &strict).unwrap().is_empty());
    let no_exact = FindSettings {
        layers: Layers {
            exact: false,
            ..Layers::ALL
        },
        ..FindSettings::new()
    };
    let found = lexicon.find("Dhaka", &no_exact).unwrap();
    assert_eq!(found[0].kind, Kind::Folded);
}

// covers: REQ-NIGHANTU-008
#[test]
fn lists_and_texts_past_the_limits_are_refused() {
    let many = vec![term("x", "x", &[]); MAX_TERMS + 1];
    assert_eq!(
        Lexicon::new(&many).unwrap_err(),
        NighantuError::TooManyTerms {
            terms: MAX_TERMS + 1
        }
    );
    let refused = |list: &[Term]| Lexicon::new(list).unwrap_err();
    assert_eq!(
        refused(&[term("a", "Dhaka", &[]), term("", "Sylhet", &[])]),
        NighantuError::EmptyId { index: 1 }
    );
    assert_eq!(
        refused(&[term("a", "Dhaka", &[]), term("a", "Sylhet", &[])]),
        NighantuError::DuplicateId { id: "a".to_owned() }
    );
    let aliases = vec!["alias"; MAX_ALIASES + 1];
    assert_eq!(
        refused(&[term("a", "Dhaka", &aliases)]),
        NighantuError::TooManyAliases {
            id: "a".to_owned(),
            aliases: MAX_ALIASES + 1
        }
    );
    let long = "x".repeat(MAX_TERM_CHARS + 1);
    assert_eq!(
        refused(&[term("a", &long, &[])]),
        NighantuError::TooLong {
            id: "a".to_owned(),
            chars: MAX_TERM_CHARS + 1
        }
    );
    assert_eq!(
        refused(&[term(&long, "Dhaka", &[])]),
        NighantuError::TooLong {
            id: "x".repeat(MAX_TERM_CHARS),
            chars: MAX_TERM_CHARS + 1
        }
    );
    assert_eq!(
        refused(&[term("a", "- -", &[])]),
        NighantuError::EmptySpelling { id: "a".to_owned() }
    );
    assert_eq!(
        refused(&[term("a", "one two three four five six seven", &[])]),
        NighantuError::TooManyWords {
            id: "a".to_owned(),
            words: 7
        }
    );
    assert!(Lexicon::new(&[term("a", "one two three four five six", &[])]).is_ok());
    let text = vec!["wind"; MAX_TEXT_WORDS + 1].join(" ");
    assert_eq!(
        lexicon().find(&text, &FindSettings::new()).unwrap_err(),
        NighantuError::TextTooLong {
            words: MAX_TEXT_WORDS + 1
        }
    );
    assert!(
        Lexicon::new(&[])
            .unwrap()
            .find("Dhaka", &FindSettings::new())
            .unwrap()
            .is_empty()
    );
}

// covers: REQ-NIGHANTU-009
#[test]
fn the_order_of_the_terms_changes_nothing() {
    let texts = [
        "we flew to DHAKA and newyork",
        "Karem checked the gearbx and the flywhel",
        "আমি ঢাকা যাব, Raheem Udin said, new york and bright line pro",
        "Chotogram Silet Dhaks Yolk",
    ];
    let given = terms();
    let mut reversed = given.clone();
    reversed.reverse();
    let mut rotated = given.clone();
    rotated.rotate_left(5);
    let lexicons: Vec<Lexicon> = [given, reversed, rotated]
        .iter()
        .map(|list| Lexicon::new(list).unwrap())
        .collect();
    for text in texts {
        let first = lexicons[0].find(text, &FindSettings::new()).unwrap();
        assert!(!first.is_empty(), "{text}");
        for lexicon in &lexicons {
            assert_eq!(
                lexicon.find(text, &FindSettings::new()).unwrap(),
                first,
                "{text}"
            );
            assert_eq!(lexicon.terms(), lexicons[0].terms());
        }
    }
}

/// A fixed pseudo-random sequence.
struct Sequence(u64);

impl Sequence {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    fn word(&mut self, shortest: u64, longest: u64) -> String {
        let length = shortest + self.next(longest - shortest + 1);
        (0..length)
            .map(|_| char::from(b'a' + u8::try_from(self.next(26)).unwrap()))
            .collect()
    }
}

// covers: REQ-NIGHANTU-010
#[test]
fn ten_thousand_terms_and_two_hundred_words_take_bounded_work() {
    let mut sequence = Sequence(7);
    let mut list: Vec<Term> = (0..10_000)
        .map(|index| {
            let words = if sequence.next(4) == 0 { 2 } else { 1 };
            let text: Vec<String> = (0..words).map(|_| sequence.word(5, 12)).collect();
            term(&format!("t{index:05}"), &text.join(" "), &[])
        })
        .collect();
    list.push(term("part-turbine-7", "Turbine-7", &[]));
    list.push(term("part-gearbox", "Gearbox", &[]));
    let lexicon = Lexicon::new(&list).unwrap();
    let mut words: Vec<String> = (0..196).map(|_| sequence.word(3, 9)).collect();
    words.insert(50, "gearbx".to_owned());
    words.insert(120, "turbine".to_owned());
    words.insert(121, "7".to_owned());
    let text = words.join(" ");
    assert_eq!(text.split(' ').count(), 199);
    let found = lexicon.find_counted(&text, &FindSettings::new()).unwrap();
    let ids: Vec<&str> = found.proposals.iter().map(|p| p.term_id.as_str()).collect();
    assert!(ids.contains(&"part-gearbox"), "{ids:?}");
    assert!(ids.contains(&"part-turbine-7"), "{ids:?}");
    let work = found.work;
    // Windows of 1 to 3 words.
    assert!(work.windows <= 199 * 3, "{work:?}");
    // The 64-bit test turns away almost every spelling of the length band.
    assert!(work.band_checks <= work.windows * 10_002, "{work:?}");
    assert!(work.distance_runs * 20 <= work.band_checks, "{work:?}");
    // Each distance is banded: at most five cells for each unit of the term.
    assert!(work.cells <= work.distance_runs * 5 * 104, "{work:?}");
    assert!(work.cells <= 2_000_000, "{work:?}");
}
