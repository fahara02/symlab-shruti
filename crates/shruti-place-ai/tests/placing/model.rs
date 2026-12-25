//! The placer and the fallback with a model in process: no network.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use shruti_core::WishFailed;
use shruti_hear::{Place, RulePlace};
use shruti_place::RulePlacer;
use shruti_place_ai::{AiFailure, AiPlacer, Fallback, Model, ModelQuestion};

use crate::dictation::{LEFT, certainty_in, description, heard, pairs, propose, texts_by_field};
use shruti_core::Certainty;

/// A model that answers from a script and keeps every question.
#[derive(Clone, Default)]
struct Scripted {
    answers: Arc<Mutex<Vec<Result<String, AiFailure>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Scripted {
    fn answering(answers: Vec<Result<String, AiFailure>>) -> Scripted {
        Scripted {
            answers: Arc::new(Mutex::new(answers)),
            asked: Arc::default(),
        }
    }
}

impl Model for Scripted {
    fn ask(&mut self, question: &ModelQuestion, _deadline: Instant) -> Result<String, AiFailure> {
        self.asked.lock().unwrap().push(question.user().to_owned());
        let mut answers = self.answers.lock().unwrap();
        if answers.is_empty() {
            return Err(AiFailure::Error);
        }
        answers.remove(0)
    }
}

// covers: REQ-AIPLACE-001
#[test]
fn the_question_numbers_the_heard_words_and_describes_the_fields() {
    let (dictation, wish) = heard(&["there is no water", "likely normal"]);
    let model = Scripted::answering(vec![Err(AiFailure::Unavailable)]);
    let asked = Arc::clone(&model.asked);
    let mut placer = AiPlacer::new(description(dictation.settings()), model);
    assert_eq!(
        placer.place(&dictation, &wish.unwrap()),
        Err(AiFailure::Unavailable)
    );
    let user = asked.lock().unwrap()[0].clone();
    for line in ["1\tthere", "3\tno", "4\twater", "5\tlikely", "6\tnormal"] {
        assert!(user.contains(line), "{line} in {user}");
    }
    assert!(user.contains("- comments: said as \"what we see\", \"comments\""));
    assert!(user.contains("terms \"in summary\", \"likely\""));
    assert!(user.contains("Cursor: none."));
}

// covers: REQ-AIPLACE-001
#[test]
fn nothing_to_place_asks_nothing() {
    let (dictation, _) = heard(&[]);
    let model = Scripted::default();
    let asked = Arc::clone(&model.asked);
    let mut placer = AiPlacer::new(description(dictation.settings()), model);
    let wish = shruti_core::PlaceWish {
        id: shruti_core::WishId {
            epoch: shruti_core::Epoch(0),
            number: 0,
        },
        owner_revision: shruti_core::Revision(0),
        until: shruti_core::TimeMs(1),
        refused: None,
    };
    assert_eq!(placer.place(&dictation, &wish), Ok(Default::default()));
    assert!(asked.lock().unwrap().is_empty());
}

// covers: REQ-AIPLACE-002, REQ-AIPLACE-003
#[test]
fn the_answer_is_taken_by_its_numbers_and_the_core_takes_it() {
    let (mut dictation, wish) = heard(&["there is no water", "likely normal"]);
    let wish = wish.unwrap();
    let answer = r#"{"comments":[{"from":1,"to":4,"text":"there is no water","row":0,
        "unsure":false}],"conclusion":[{"from":5,"to":6,"text":"likely malignant","row":0,
        "unsure":false}],"side":[]}"#;
    let model = Scripted::answering(vec![Ok(answer.to_owned())]);
    let mut placer = AiPlacer::new(description(dictation.settings()), model);
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    assert_eq!((placer.report().values, placer.report().dropped), (2, 1));
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    assert_eq!(
        texts_by_field(&dictation),
        pairs(&[
            ("comments", "there is no water"),
            ("not placed", "likely normal")
        ])
    );
}

// covers: REQ-AIPLACE-005
#[test]
fn a_broken_answer_is_a_failure_of_the_wish() {
    let (dictation, wish) = heard(&["there is no water"]);
    let model = Scripted::answering(vec![Ok("Sure! Here you go.".to_owned())]);
    let mut placer = AiPlacer::new(description(dictation.settings()), model);
    assert_eq!(
        placer.propose(&dictation, &wish.unwrap(), LEFT),
        Err(WishFailed::Error)
    );
    assert_eq!(placer.report().failure, Some(AiFailure::Broken));
}

// covers: REQ-AIPLACE-006
#[test]
fn when_the_model_fails_the_rules_place_the_words() {
    let (mut dictation, wish) = heard(&["comments.", "there is no water"]);
    let wish = wish.unwrap();
    let description = description(dictation.settings());
    let model = Scripted::answering(vec![Err(AiFailure::TimedOut)]);
    let ai = AiPlacer::new(description.clone(), model);
    let mut placer = Fallback::new(ai, RulePlace::new(RulePlacer::new(description)));
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    assert_eq!(placer.fell_back(), 1);
    assert_eq!(placer.last_failure(), Some(WishFailed::Error));
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    assert_eq!(
        texts_by_field(&dictation),
        pairs(&[
            ("comments", "there is no water"),
            ("instruction", "comments.")
        ])
    );
}

/// The placer asking a model that answers `answer`, over a dictation that heard `texts`; the
/// values dropped and the items the core then shows.
fn placed(texts: &[&str], answer: &str) -> (u32, Vec<(String, String)>, Option<Certainty>) {
    let (mut dictation, wish) = heard(texts);
    let wish = wish.unwrap();
    let model = Scripted::answering(vec![Ok(answer.to_owned())]);
    let mut placer = AiPlacer::new(description(dictation.settings()), model);
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    let refusals = propose(&mut dictation, &wish, proposal.clone());
    assert!(refusals.is_empty(), "{refusals:?} {proposal:?}");
    let certainty = certainty_in(&dictation, "comments");
    (
        placer.report().dropped,
        texts_by_field(&dictation),
        certainty,
    )
}

fn comments(from: u64, to: u64, text: &str) -> String {
    format!(
        r#"{{"comments":[{{"from":{from},"to":{to},"text":"{text}","row":0,"unsure":false}}],
            "conclusion":[],"side":[]}}"#
    )
}

// covers: REQ-AIPLACE-002, REQ-AIPLACE-003
#[test]
fn a_heard_minus_five_is_never_placed_as_five() {
    let (dropped, texts, certainty) = placed(&["level -5 today"], &comments(1, 3, "level 5 today"));
    assert_eq!(dropped, 1);
    assert_eq!(texts, pairs(&[("not placed", "level -5 today")]));
    assert_eq!(certainty, None);
    let (dropped, texts, certainty) =
        placed(&["level -5 today"], &comments(1, 3, "level -5 today"));
    assert_eq!(dropped, 0);
    assert_eq!(texts, pairs(&[("comments", "level -5 today")]));
    assert_eq!(certainty, Some(Certainty::Certain));
    let (dropped, _, certainty) = placed(&["level 5 today"], &comments(1, 3, "level -5 today"));
    assert_eq!((dropped, certainty), (1, None));
}

// covers: REQ-AIPLACE-002, REQ-AIPLACE-003
#[test]
fn a_heard_no_with_a_stop_is_not_placed_as_a_bare_no() {
    let (dropped, texts, _) = placed(&["No. water seen"], &comments(1, 1, "no"));
    assert_eq!(dropped, 1);
    assert_eq!(texts, pairs(&[("not placed", "No. water seen")]));
    let (dropped, texts, certainty) =
        placed(&["No. water seen"], &comments(1, 3, "no. water seen"));
    assert_eq!(dropped, 0);
    assert_eq!(texts, pairs(&[("comments", "No. water seen")]));
    assert_eq!(certainty, Some(Certainty::Certain));
}
