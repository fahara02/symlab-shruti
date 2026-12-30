//! Numbers, units and patterns kept exact and attached to proposals; the units a host adds;
//! the host's priors.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use shruti_nighantu::{
    Attached, AttachedKind, FindSettings, Kind, Lexicon, MAX_UNIT_CHARS, MAX_UNITS, NighantuError,
    Proposal, Term,
};

fn term(id: &str, text: &str, prior: u32) -> Term {
    Term {
        id: id.to_owned(),
        text: text.to_owned(),
        aliases: Vec::new(),
        prior,
    }
}

fn lexicon() -> Lexicon {
    Lexicon::new(&[
        term("city-dhaka", "Dhaka", 0),
        term("city-sylhet", "Sylhet", 0),
        term("part-turbine-7", "Turbine-7", 0),
        term("part-gearbox", "Gearbox", 0),
        term("part-flywheel", "Flywheel", 0),
        term("part-valve-25", "Valve 25", 0),
    ])
    .unwrap()
}

fn find(text: &str) -> Vec<Proposal> {
    lexicon().find(text, &FindSettings::new()).unwrap()
}

fn fixed(start: usize, end: usize, text: &str, kind: AttachedKind) -> Attached {
    Attached {
        span: (start, end),
        text: text.to_owned(),
        kind,
    }
}

use AttachedKind::{Number, Pattern, Unit};

// covers: REQ-NIGHANTU-012
#[test]
fn numbers_units_and_patterns_are_attached_as_written() {
    let found = find("turbine-7 500 mg");
    assert_eq!((found[0].span, found[0].kind), ((0, 9), Kind::Folded));
    assert_eq!(
        found[0].attached,
        vec![fixed(10, 13, "500", Number), fixed(14, 16, "mg", Unit)]
    );
    let found = find("Gearbox ৫০০ মি.গ্রা.");
    assert_eq!(
        found[0].attached,
        vec![fixed(8, 11, "৫০০", Number), fixed(12, 20, "মি.গ্রা.", Unit)]
    );
    // None after the span: the ones right before it.
    let found = find("2.5 ml Flywheel");
    assert_eq!(found[0].span, (7, 15));
    assert_eq!(
        found[0].attached,
        vec![fixed(0, 3, "2.5", Number), fixed(4, 6, "ml", Unit)]
    );
    let found = find("gearbx 1+0+1");
    assert_eq!(found[0].kind, Kind::Edit { distance: 1 });
    assert_eq!(found[0].attached, vec![fixed(7, 12, "1+0+1", Pattern)]);
    // A unit written straight after its number, and a counting word.
    let found = find("Gearbox 500mg, Dhaka ৩টা");
    assert_eq!(
        found[0].attached,
        vec![fixed(8, 11, "500", Number), fixed(11, 13, "mg", Unit)]
    );
    assert_eq!(
        found[1].attached,
        vec![fixed(21, 22, "৩", Number), fixed(22, 24, "টা", Unit)]
    );
    // A unit is only a unit after a number; a word with digits in it is a plain word.
    assert!(find("mg Gearbox")[0].attached.is_empty());
    assert!(find("Gearbox 7th")[0].attached.is_empty());
    // A run between two proposals goes with the first.
    let found = find("Dhaka 5 kg Sylhet");
    assert_eq!(
        found[0].attached,
        vec![fixed(6, 7, "5", Number), fixed(8, 10, "kg", Unit)]
    );
    assert!(found[1].attached.is_empty());
}

// covers: REQ-NIGHANTU-012
#[test]
fn numbers_are_never_matched_loosely() {
    // The term's number must be there as written: 8 is not 7, and 2 5 is not 25.
    assert!(find("turbine 8").is_empty());
    assert!(find("valve 2 5").is_empty());
    let found = find("valve 25");
    assert_eq!(
        (found[0].term_id.as_str(), found[0].kind),
        ("part-valve-25", Kind::Folded)
    );
    // The words around an equal number may still be a few edits away.
    let found = find("turbin-7");
    assert_eq!(found[0].term_id, "part-turbine-7");
    assert_eq!(
        (found[0].kind, found[0].score_permille),
        (Kind::Edit { distance: 1 }, 758)
    );
    assert_eq!(found[0].span, (0, 8));
    // Bengali digits are the same number.
    let found = find("Turbine ৭");
    assert_eq!(found[0].kind, Kind::Folded);
}

// covers: REQ-NIGHANTU-013
#[test]
fn a_host_adds_units_within_limits() {
    let terms = [term("part-gearbox", "Gearbox", 0)];
    let plain = Lexicon::new(&terms).unwrap();
    let found = plain.find("Gearbox 3 rev", &FindSettings::new()).unwrap();
    assert_eq!(found[0].attached, vec![fixed(8, 9, "3", Number)]);
    let more = Lexicon::with_units(&terms, &["Rev"]).unwrap();
    let found = more.find("Gearbox 3 rev", &FindSettings::new()).unwrap();
    assert_eq!(
        found[0].attached,
        vec![fixed(8, 9, "3", Number), fixed(10, 13, "rev", Unit)]
    );
    // Units are read in any case.
    let found = plain.find("Gearbox 3 MG", &FindSettings::new()).unwrap();
    assert_eq!(found[0].attached[1], fixed(10, 12, "MG", Unit));
    let many = vec!["u"; MAX_UNITS + 1];
    assert_eq!(
        Lexicon::with_units(&terms, &many).unwrap_err(),
        NighantuError::TooManyUnits {
            units: MAX_UNITS + 1
        }
    );
    let long = "u".repeat(MAX_UNIT_CHARS + 1);
    for (bad, shown) in [
        ("", String::new()),
        ("two words", "two words".to_owned()),
        ("9x", "9x".to_owned()),
        (long.as_str(), "u".repeat(MAX_UNIT_CHARS)),
    ] {
        assert_eq!(
            Lexicon::with_units(&terms, &[bad]).unwrap_err(),
            NighantuError::BadUnit { unit: shown }
        );
    }
}

// covers: REQ-NIGHANTU-014
#[test]
fn priors_rank_candidates_of_equal_or_near_scores() {
    let ids = |found: &[Proposal]| -> Vec<String> {
        let first = &found[0];
        std::iter::once(first.term_id.clone())
            .chain(first.others.iter().map(|other| other.term_id.clone()))
            .collect()
    };
    // Equal scores: the id order, unless a prior says otherwise.
    let even = Lexicon::new(&[term("city-a", "Sylhet", 0), term("city-b", "Sylhet", 0)]).unwrap();
    assert_eq!(
        ids(&even.find("Sylhet", &FindSettings::new()).unwrap()),
        ["city-a", "city-b"]
    );
    let leaning =
        Lexicon::new(&[term("city-b", "Sylhet", 3), term("city-a", "Sylhet", 0)]).unwrap();
    assert_eq!(
        ids(&leaning.find("Sylhet", &FindSettings::new()).unwrap()),
        ["city-b", "city-a"]
    );
    // Near scores: the prior counts only within the band.
    let names = Lexicon::new(&[
        term("person-kareem", "Kareem", 0),
        term("person-karim", "Karim", 5),
    ])
    .unwrap();
    let found = names.find("Karem", &FindSettings::new()).unwrap();
    assert_eq!(ids(&found), ["person-kareem", "person-karim"]);
    let band = FindSettings {
        prior_band_permille: 50,
        ..FindSettings::new()
    };
    let found = names.find("Karem", &band).unwrap();
    assert_eq!(ids(&found), ["person-karim", "person-kareem"]);
    assert_eq!(found[0].score_permille, 700);
    let narrow = FindSettings {
        prior_band_permille: 20,
        ..FindSettings::new()
    };
    assert_eq!(
        ids(&names.find("Karem", &narrow).unwrap()),
        ["person-kareem", "person-karim"]
    );
}
