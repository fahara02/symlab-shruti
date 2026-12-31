//! The diarization error rate through Tula, on the vectors the JavaScript port shares
//! (`tests/der/vectors.json`, with the RTTM files beside it): the same numbers on both sides.
#![cfg(feature = "kantha")]
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

use serde_json::{Value, json};
use shruti_tula::diarization::{
    Der, DerFailure, DerSettings, Label, Segment, der, der_of_rttm, parse_rttm,
};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/der/");

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{FOLDER}{name}")).unwrap()
}

fn settings_of(case: &Value) -> DerSettings {
    DerSettings::default()
        .with_collar_samples(case["collarSamples"].as_u64().unwrap())
        .with_skip_overlap(case["skipOverlap"].as_bool().unwrap())
}

fn shown(scored: &Der) -> Value {
    let mapping: Vec<Value> = scored
        .mapping
        .iter()
        .map(|(reference, hypothesis)| json!([reference.as_str(), hypothesis.as_str()]))
        .collect();
    json!({
        "scored": scored.scored,
        "missed": scored.missed,
        "falseAlarm": scored.false_alarm,
        "confusion": scored.confusion,
        "permille": scored.permille(),
        "mapping": mapping,
    })
}

fn segments_of(list: &Value) -> Vec<Segment> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|segment| Segment {
            start: segment[0].as_u64().unwrap(),
            end: segment[1].as_u64().unwrap(),
            speaker: Label::new(segment[2].as_str().unwrap()).unwrap(),
        })
        .collect()
}

fn vectors() -> Value {
    serde_json::from_str(&read("vectors.json")).unwrap()
}

// covers: REQ-SPEAKERS-009
#[test]
fn the_shared_rttm_vectors_score_the_same_here_as_in_the_javascript_port() {
    let vectors = vectors();
    let rate = u32::try_from(vectors["sampleRate"].as_u64().unwrap()).unwrap();
    let mut corpus = Der::default();
    for case in vectors["rttm"].as_array().unwrap() {
        let texts = (
            read(case["reference"].as_str().unwrap()),
            read(case["hypothesis"].as_str().unwrap()),
        );
        let file = case["file"].as_str();
        let scored = der_of_rttm((&texts.0, &texts.1), file, rate, settings_of(case)).unwrap();
        assert_eq!(shown(&scored), case["expected"], "{}", case["name"]);
        corpus = corpus.plus(&scored);
    }
    let summed = &vectors["corpus"]["expected"];
    assert_eq!(json!(corpus.scored), summed["scored"]);
    assert_eq!(json!(corpus.errors()), summed["errors"]);
    assert_eq!(json!(corpus.permille()), summed["permille"]);
}

// covers: REQ-SPEAKERS-009
#[test]
fn the_shared_segment_vectors_score_the_same_here_as_in_the_javascript_port() {
    for case in vectors()["segments"].as_array().unwrap() {
        let reference = segments_of(&case["reference"]);
        let hypothesis = segments_of(&case["hypothesis"]);
        let scored = der(&reference, &hypothesis, settings_of(case));
        match case["expected"].get("error").and_then(Value::as_str) {
            Some(kind) => {
                let found = format!("{:?}", scored.unwrap_err()).to_lowercase();
                assert!(
                    found.starts_with(&kind.to_lowercase()),
                    "{}: {found}",
                    case["name"]
                );
            }
            None => assert_eq!(
                shown(&scored.unwrap()),
                case["expected"],
                "{}",
                case["name"]
            ),
        }
    }
}

// covers: REQ-SPEAKERS-009
#[test]
fn the_shared_rttm_errors_are_the_same_here_as_in_the_javascript_port() {
    for case in vectors()["rttmErrors"].as_array().unwrap() {
        let rate = u32::try_from(case["sampleRate"].as_u64().unwrap()).unwrap();
        let error =
            parse_rttm(case["text"].as_str().unwrap(), case["file"].as_str(), rate).unwrap_err();
        let wanted = &case["error"];
        assert_eq!(json!(error.line), wanted["line"], "{}", case["name"]);
        assert_eq!(json!(format!("{:?}", error.problem)), wanted["problem"]);
    }
}

#[test]
fn a_bad_line_says_which_text_it_is_in() {
    let good = "SPEAKER t 1 0 1 <NA> <NA> a <NA> <NA>\n";
    let bad = "SPEAKER t 1 x 1 <NA> <NA> a <NA> <NA>\n";
    let settings = DerSettings::default();
    assert!(matches!(
        der_of_rttm((bad, good), None, 16_000, settings),
        Err(DerFailure::Reference(_))
    ));
    assert!(matches!(
        der_of_rttm((good, bad), None, 16_000, settings),
        Err(DerFailure::Hypothesis(_))
    ));
}
