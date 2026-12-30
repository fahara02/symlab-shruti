//! The vectors the JavaScript port (`npm/shruti-nighantu`) is checked against: lexicons, texts,
//! settings and the proposals the crate gives, written to `tests/vectors.json`.
#![allow(
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::too_many_lines,
    missing_docs,
    unused_results
)]

use shruti_nighantu::{
    Attached, AttachedKind, Candidate, FindSettings, Kind, Layers, Lexicon, Proposal, Term,
    sound_key, transliterate,
};

fn term(id: &str, text: &str, aliases: &[&str]) -> Term {
    Term {
        id: id.to_owned(),
        text: text.to_owned(),
        aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        prior: 0,
    }
}

fn prior_term(id: &str, text: &str, prior: u32) -> Term {
    Term {
        prior,
        ..term(id, text, &[])
    }
}

/// The units a lexicon is given besides the defaults.
fn units(name: &str) -> Vec<&'static str> {
    if name == "quantities" {
        vec!["rev", "Nm"]
    } else {
        Vec::new()
    }
}

fn lexicons() -> Vec<(&'static str, Vec<Term>)> {
    vec![
        (
            "main",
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
            ],
        ),
        (
            "quantities",
            vec![
                prior_term("part-turbine-7", "Turbine-7", 0),
                prior_term("part-gearbox", "Gearbox", 0),
                prior_term("part-valve-25", "Valve 25", 0),
                prior_term("person-karim", "Karim", 5),
                prior_term("person-kareem", "Kareem", 0),
                prior_term("city-a", "Sylhet", 0),
                prior_term("city-b", "Sylhet", 3),
                prior_term("city-dhaka", "Dhaka", 0),
            ],
        ),
        (
            "bengali",
            vec![
                term("city-ctg", "চট্টগ্রাম", &[]),
                term("city-kolkata", "কলকাতা", &["Kolkata"]),
                term("place-bari", "বা\u{09DC}ি", &[]),
                term("thing-bank", "ব্যাংক", &[]),
                term("person-hasan", "হাসান", &["Hasan"]),
            ],
        ),
    ]
}

fn settings(name: &str) -> FindSettings {
    let only_edit = Layers {
        exact: false,
        folded: false,
        edit: true,
        phonetic: false,
        transliterated: false,
    };
    let base = FindSettings::new();
    match name {
        "edit-only" => FindSettings {
            layers: only_edit,
            ..base
        },
        "strict" => FindSettings {
            min_score_permille: 601,
            ..base
        },
        "two" => FindSettings {
            max_proposals: 2,
            max_others: 0,
            ..base
        },
        "no-exact" => FindSettings {
            layers: Layers {
                exact: false,
                ..Layers::ALL
            },
            ..base
        },
        "band" => FindSettings {
            prior_band_permille: 50,
            ..base
        },
        "low" => FindSettings {
            min_score_permille: 500,
            max_others: 5,
            ..base
        },
        _ => base,
    }
}

fn cases() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    vec![
        ("exact", "main", "default", "Check Turbine-7 today"),
        ("folded", "main", "default", "we flew to DHAKA and newyork"),
        ("diacritics", "main", "default", "Dhākä (Gearbox), then"),
        ("digits", "main", "default", "turbine ৭"),
        (
            "edits",
            "main",
            "default",
            "the gearbx, the gaerbox and the flywhel",
        ),
        ("short", "main", "edit-only", "Axe Yolk Silet Sylhte"),
        ("two edits", "main", "default", "Chotogram"),
        ("phonetic", "main", "default", "Silet and Raheem Udin"),
        ("transliterated", "main", "default", "আমি ঢাকা যাব, সিলেট থেকে"),
        ("bengali alias", "main", "default", "রহিম উদ্দিন"),
        (
            "multi-word",
            "main",
            "default",
            "try the bright line pro, new yrok",
        ),
        (
            "joined and split",
            "main",
            "default",
            "Brightlinepro and gear box",
        ),
        ("overlap", "main", "default", "new york, New York, new York"),
        ("others", "main", "low", "Karem"),
        ("at most two", "main", "two", "Dhaka Sylhet Gearbox Karem"),
        ("strict", "main", "strict", "Silet Dhaks"),
        ("no exact", "main", "no-exact", "Dhaka"),
        ("nothing", "main", "default", ""),
        ("calm", "main", "default", "the weather is calm"),
        ("zero width", "main", "default", "Gear\u{200C}box Dha'ka"),
        (
            "latin to bengali",
            "bengali",
            "default",
            "chottogram, Kolkatta and bari",
        ),
        (
            "bengali forms",
            "bengali",
            "default",
            "বাড\u{09BC}ি বা\u{200C}\u{09DC}ি কলখতা",
        ),
        ("bank", "bengali", "low", "bank, banking, Hashan"),
        (
            "amounts",
            "quantities",
            "default",
            "turbine-7 500 mg, Gearbox ৫০০ মি.গ্রা.",
        ),
        (
            "before",
            "quantities",
            "default",
            "2.5 ml Turbine-7 then 3 rev gearbx 1+0+1",
        ),
        (
            "glued",
            "quantities",
            "default",
            "Gearbox 500mg, Dhaka ৩টা and 12 NM, 4Nm",
        ),
        (
            "plain digits",
            "quantities",
            "default",
            "mg Gearbox 7th, Dhaka 5 kg Sylhet",
        ),
        (
            "no loose numbers",
            "quantities",
            "default",
            "turbine 8, valve 2 5, valve 25, turbin-7",
        ),
        ("equal priors", "quantities", "default", "Sylhet"),
        ("band", "quantities", "band", "Karem"),
        ("no band", "quantities", "default", "Karem"),
        (
            "decimals",
            "quantities",
            "default",
            "Dhaka 1,5 or ১.৫ and 2. then 3.x",
        ),
    ]
}

fn key_texts() -> Vec<&'static str> {
    vec![
        "Dhaka",
        "Dakha",
        "ঢাকা",
        "turbine-7",
        "Sylhet",
        "সিলেট",
        "Philip",
        "Vikram",
        "Bikram",
        "Hasan",
        "হাসান",
        "Aziz",
        "Gearbox",
        "Cecil",
        "কলম",
        "ব্যাংক",
        "bank",
        "চট্টগ্রাম",
        "বাড\u{09BC}ি",
        "Wright",
        "Hhh",
        "x",
        "",
    ]
}

/// A JSON string.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}') => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

fn term_json(term: &Term) -> String {
    let aliases: Vec<String> = term.aliases.iter().map(|alias| quote(alias)).collect();
    format!(
        "      {{ \"id\": {}, \"text\": {}, \"aliases\": {}, \"prior\": {} }}",
        quote(&term.id),
        quote(&term.text),
        list(&aliases),
        term.prior
    )
}

fn settings_json(settings: &FindSettings) -> String {
    let layers = settings.layers;
    format!(
        concat!(
            "{{ \"minScorePermille\": {}, \"maxProposals\": {}, \"maxOthers\": {}, ",
            "\"layers\": {{ \"exact\": {}, \"folded\": {}, \"edit\": {}, \"phonetic\": {}, ",
            "\"transliterated\": {} }}, \"priorBandPermille\": {} }}"
        ),
        settings.min_score_permille,
        settings.max_proposals,
        settings.max_others,
        layers.exact,
        layers.folded,
        layers.edit,
        layers.phonetic,
        layers.transliterated,
        settings.prior_band_permille
    )
}

fn kind_json(kind: Kind) -> String {
    match kind {
        Kind::Exact => "\"kind\": \"exact\"".to_owned(),
        Kind::Folded => "\"kind\": \"folded\"".to_owned(),
        Kind::Edit { distance } => format!("\"kind\": \"edit\", \"distance\": {distance}"),
        Kind::Phonetic => "\"kind\": \"phonetic\"".to_owned(),
        Kind::Transliterated => "\"kind\": \"transliterated\"".to_owned(),
    }
}

fn candidate_json(candidate: &Candidate) -> String {
    format!(
        "{{ \"termId\": {}, \"termText\": {}, \"matched\": {}, \"scorePermille\": {}, {} }}",
        quote(&candidate.term_id),
        quote(&candidate.term_text),
        quote(&candidate.matched),
        candidate.score_permille,
        kind_json(candidate.kind)
    )
}

fn attached_json(attached: &Attached) -> String {
    let kind = match attached.kind {
        AttachedKind::Number => "number",
        AttachedKind::Unit => "unit",
        AttachedKind::Pattern => "pattern",
    };
    format!(
        "{{ \"span\": [{}, {}], \"text\": {}, \"kind\": \"{kind}\" }}",
        attached.span.0,
        attached.span.1,
        quote(&attached.text)
    )
}

fn proposal_json(proposal: &Proposal) -> String {
    let best = Candidate {
        term_id: proposal.term_id.clone(),
        term_text: proposal.term_text.clone(),
        matched: proposal.matched.clone(),
        score_permille: proposal.score_permille,
        kind: proposal.kind,
    };
    let others: Vec<String> = proposal.others.iter().map(candidate_json).collect();
    let best = candidate_json(&best);
    let attached: Vec<String> = proposal.attached.iter().map(attached_json).collect();
    format!(
        concat!(
            "        {{ \"span\": [{}, {}], \"heard\": {}, {},\n",
            "          \"others\": {},\n          \"attached\": {} }}"
        ),
        proposal.span.0,
        proposal.span.1,
        quote(&proposal.heard),
        best.trim_start_matches("{ ").trim_end_matches(" }"),
        list(&others),
        list(&attached)
    )
}

fn case_json(case: &(&str, &str, &str, &str), built: &[(&str, Lexicon)]) -> String {
    let (name, lexicon_name, settings_name, text) = case;
    let lexicon = &built
        .iter()
        .find(|(name, _)| name == lexicon_name)
        .unwrap()
        .1;
    let settings = settings(settings_name);
    let proposals: Vec<String> = lexicon
        .find(text, &settings)
        .unwrap()
        .iter()
        .map(proposal_json)
        .collect();
    let proposals = if proposals.is_empty() {
        "[]".to_owned()
    } else {
        format!("[\n{}\n      ]", proposals.join(",\n"))
    };
    format!(
        concat!(
            "    {{\n      \"name\": {}, \"lexicon\": {},\n      \"settings\": {},\n",
            "      \"text\": {},\n      \"proposals\": {}\n    }}"
        ),
        quote(name),
        quote(lexicon_name),
        settings_json(&settings),
        quote(text),
        proposals
    )
}

fn vectors() -> String {
    let given = lexicons();
    let built: Vec<(&str, Lexicon)> = given
        .iter()
        .map(|(name, terms)| (*name, Lexicon::with_units(terms, &units(name)).unwrap()))
        .collect();
    let lexicons: Vec<String> = given
        .iter()
        .map(|(name, terms)| {
            let terms: Vec<String> = terms.iter().map(term_json).collect();
            let units: Vec<String> = units(name).iter().map(|unit| quote(unit)).collect();
            format!(
                "    {}: {{\n    \"units\": {},\n    \"terms\": [\n{}\n    ] }}",
                quote(name),
                list(&units),
                terms.join(",\n")
            )
        })
        .collect();
    let keys: Vec<String> = key_texts()
        .iter()
        .map(|text| {
            let row = [
                quote(text),
                quote(&transliterate(text)),
                quote(&sound_key(text)),
            ];
            format!("    {}", list(&row))
        })
        .collect();
    let cases: Vec<String> = cases().iter().map(|case| case_json(case, &built)).collect();
    format!(
        "{{\n  \"lexicons\": {{\n{}\n  }},\n  \"keys\": [\n{}\n  ],\n  \"cases\": [\n{}\n  ]\n}}\n",
        lexicons.join(",\n"),
        keys.join(",\n"),
        cases.join(",\n")
    )
}

/// Writes or checks `tests/vectors.json`. With SHRUTI_NIGHANTU_WRITE=1 it writes them.
// covers: REQ-NIGHANTU-011
#[test]
fn the_vectors_file_matches() {
    let text = vectors();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.json");
    if std::env::var("SHRUTI_NIGHANTU_WRITE").is_ok_and(|value| value == "1") {
        let written = std::fs::write(path, &text);
        assert!(written.is_ok(), "write the vectors");
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    assert_eq!(
        kept, text,
        "tests/vectors.json is out of date: run with SHRUTI_NIGHANTU_WRITE=1"
    );
}
