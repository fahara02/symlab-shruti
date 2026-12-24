//! The provider adapters against a fake server on this computer: what they send, what they make
//! of each answer, and that the proposals they lead to are ones the core takes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use shruti_core::*;
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{Driver, FakeClock, Place, Recognise, RulePlace, World};
use shruti_place::RulePlacer;
use shruti_place_ai::*;

use crate::dictation::texts_by_field;
use crate::dictation::{LEFT, certainty_in, description, heard, pairs, propose, settings};
use crate::server::{Reply, Server, nobody};

const KEY: &str = "sk-test-key-never-shown";

fn claude(address: &str) -> AnthropicModel {
    let key = Secret::new(KEY.to_owned()).unwrap();
    let settings = ModelSettings::new(address, ANTHROPIC_PATH, ANTHROPIC_MODEL_DEFAULT)
        .unwrap()
        .with_key(key);
    AnthropicModel::new(settings).unwrap()
}

fn chat(address: &str) -> OpenAiModel {
    let settings = ModelSettings::new(address, CHAT_COMPLETIONS_PATH, "local-model")
        .unwrap()
        .with_answer_bytes_max(4_096)
        .unwrap();
    OpenAiModel::new(settings).unwrap()
}

/// A Messages API answer whose text is `text`.
fn claude_says(text: &Json) -> Reply {
    let body = json!({
        "id": "msg_test", "type": "message", "role": "assistant",
        "content": [{"type": "text", "text": text.to_string()}],
        "stop_reason": "end_turn"
    });
    Reply::Json(200, body.to_string())
}

/// A chat completions answer whose content is `text`.
fn chat_says(text: &str) -> Reply {
    let body = json!({
        "choices": [{"index": 0, "finish_reason": "stop",
            "message": {"role": "assistant", "content": text, "refusal": null}}]
    });
    Reply::Json(200, body.to_string())
}

/// A value taking heard words `from` to `to`, both included, with their text as a check.
fn value(from: u64, to: u64, text: &str, unsure: bool) -> Json {
    json!({"from": from, "to": to, "text": text, "row": 0, "unsure": unsure})
}

// covers: REQ-AIPLACE-001, REQ-AIPLACE-003, REQ-AIPLACE-004
#[test]
fn a_good_structured_answer_becomes_a_proposal_the_core_takes() {
    let answer = json!({
        "comments": [value(1, 4, "there is no water", false)],
        "conclusion": [value(8, 9, "likely normal", true)],
        "side": [value(7, 7, "left", false)]
    });
    let server = Server::start(move |_| claude_says(&answer));
    let (mut dictation, wish) = heard(&["there is no water on the left", "likely normal"]);
    let wish = wish.unwrap();
    let mut placer = AiPlacer::new(description(dictation.settings()), claude(&server.address));
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    let expected = [
        ("comments", "there is no water"),
        ("conclusion", "likely normal"),
        ("not placed", "on the"),
        ("side", "left"),
    ];
    assert_eq!(texts_by_field(&dictation), pairs(&expected));
    assert_eq!(
        certainty_in(&dictation, "conclusion"),
        Some(Certainty::ToConfirm)
    );
    let seen = server.seen().remove(0);
    assert_eq!(seen.line.trim(), "POST /v1/messages HTTP/1.1");
    assert_eq!(seen.header("x-api-key"), Some(KEY));
    assert_eq!(seen.header("anthropic-version"), Some(ANTHROPIC_VERSION));
    let body = seen.json();
    assert_eq!(body["model"], ANTHROPIC_MODEL_DEFAULT);
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    let schema = &body["output_config"]["format"]["schema"];
    assert_eq!(
        schema["required"],
        json!(["comments", "conclusion", "side"])
    );
    assert_eq!(schema["additionalProperties"], false);
    assert!(body.get("temperature").is_none());
    let item = &schema["properties"]["comments"]["items"];
    assert_eq!(
        item["required"],
        json!(["from", "to", "text", "row", "unsure"])
    );
    assert_eq!(item["properties"]["from"]["type"], "integer");
    assert_eq!(item["additionalProperties"], false);
    let user = body["messages"][0]["content"].as_str().unwrap();
    assert!(user.contains("1\tthere") && user.contains("7\tleft") && user.contains("9\tnormal"));
}

// covers: REQ-AIPLACE-001
#[test]
fn the_chat_interface_asks_for_a_strict_schema() {
    let server = Server::start(|_| chat_says(r#"{"comments":[],"conclusion":[],"side":[]}"#));
    let (dictation, wish) = heard(&["there is no water"]);
    let mut placer = AiPlacer::new(description(dictation.settings()), chat(&server.address));
    placer.place(&dictation, &wish.unwrap()).unwrap();
    let seen = server.seen().remove(0);
    assert_eq!(seen.line.trim(), "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(seen.header("authorization"), None);
    let body = seen.json();
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["response_format"]["json_schema"]["strict"], true);
    assert_eq!(body["response_format"]["json_schema"]["name"], SCHEMA_NAME);
    assert_eq!(body["messages"][0]["role"], "system");
}

// covers: REQ-AIPLACE-002
#[test]
fn a_value_not_heard_is_dropped_and_counted() {
    let answer = r#"{"comments":[{"from":1,"to":3,"text":"there is water","row":0,
        "unsure":false}],"conclusion":[],"side":[]}"#;
    let server = Server::start(move |_| chat_says(answer));
    let (mut dictation, wish) = heard(&["there is no water"]);
    let wish = wish.unwrap();
    let mut placer = AiPlacer::new(description(dictation.settings()), chat(&server.address));
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    assert_eq!(placer.report().dropped, 1);
    assert_eq!(placer.dropped_total(), 1);
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    assert_eq!(
        texts_by_field(&dictation),
        pairs(&[("not placed", "there is no water")])
    );
}

// covers: REQ-AIPLACE-002
#[test]
fn a_model_that_corrects_left_to_right_gets_nothing_it_did_not_hear() {
    let answer = json!({
        "comments": [value(1, 4, "water on the right", false)],
        "conclusion": [],
        "side": [value(4, 4, "right", false)]
    });
    let server = Server::start(move |_| claude_says(&answer));
    let (mut dictation, wish) = heard(&["water on the left"]);
    let wish = wish.unwrap();
    let mut placer = AiPlacer::new(description(dictation.settings()), claude(&server.address));
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    assert_eq!(placer.report().dropped, 2);
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    assert_eq!(
        texts_by_field(&dictation),
        pairs(&[("not placed", "water on the left")])
    );
}

// covers: REQ-AIPLACE-002
#[test]
fn a_model_that_corrects_left_to_right_gets_only_a_heard_right() {
    let answer = json!({"comments": [], "conclusion": [], "side": [value(5, 5, "right", false)]});
    let server = Server::start(move |_| claude_says(&answer));
    let (mut dictation, wish) = heard(&["left engine is fine.", "right engine has water"]);
    let wish = wish.unwrap();
    let mut placer = AiPlacer::new(description(dictation.settings()), claude(&server.address));
    let proposal = placer.propose(&dictation, &wish, LEFT).unwrap();
    let side = &proposal.items[0];
    assert_eq!(
        side.spans[0].source,
        Source::Part(PartNo(1)),
        "the heard right"
    );
    assert!(propose(&mut dictation, &wish, proposal).is_empty());
    let expected = [
        ("not placed", "engine has water"),
        ("not placed", "left engine is fine."),
        ("side", "right"),
    ];
    assert_eq!(texts_by_field(&dictation), pairs(&expected));
}

fn fails_with(reply: impl Fn() -> Reply + Send + 'static, budget_ms: u64) -> AiFailure {
    let server = Server::start(move |_| reply());
    let (dictation, wish) = heard(&["there is no water"]);
    let mut placer = AiPlacer::new(description(dictation.settings()), chat(&server.address))
        .with_budget(DurationMs(budget_ms));
    placer.place(&dictation, &wish.unwrap()).unwrap_err()
}

// covers: REQ-AIPLACE-005
#[test]
fn malformed_and_schema_breaking_answers_are_broken() {
    let broken = [
        "not json at all",
        "```json\n{\"comments\":[],\"conclusion\":[],\"side\":[]}\n```",
        r#"{"comments":[],"conclusion":[]}"#,
        r#"{"comments":[{"text":"water","row":0}],"conclusion":[],"side":[]}"#,
        r#"{"comments":[],"conclusion":[],"side":[],"comment":"done"}"#,
    ];
    for text in broken {
        let text = text.to_owned();
        assert_eq!(
            fails_with(move || chat_says(&text), 5_000),
            AiFailure::Broken
        );
    }
    let not_json = || Reply::Json(200, "<html>busy</html>".to_owned());
    assert_eq!(fails_with(not_json, 5_000), AiFailure::Broken);
    let cut = || {
        let body = json!({"choices": [{"finish_reason": "length", "message": {"content": "{"}}]});
        Reply::Json(200, body.to_string())
    };
    assert_eq!(fails_with(cut, 5_000), AiFailure::Broken);
}

// covers: REQ-AIPLACE-005
#[test]
fn an_oversized_answer_is_broken() {
    assert_eq!(fails_with(|| Reply::Huge(64_000), 5_000), AiFailure::Broken);
}

// covers: REQ-AIPLACE-005
#[test]
fn a_slow_model_times_out_within_the_budget() {
    let started = Instant::now();
    let slow = || Reply::Slow(Duration::from_secs(3), 200, "{}".to_owned());
    assert_eq!(fails_with(slow, 300), AiFailure::TimedOut);
    assert!(started.elapsed() < Duration::from_millis(2_000));
}

// covers: REQ-AIPLACE-005
#[test]
fn a_slow_model_is_given_up_within_the_time_the_core_still_gives() {
    let server = Server::start(|_| Reply::Slow(Duration::from_secs(3), 200, "{}".to_owned()));
    let (dictation, wish) = heard(&["there is no water"]);
    let mut placer = AiPlacer::new(description(dictation.settings()), chat(&server.address));
    let started = Instant::now();
    let answer = placer.propose(&dictation, &wish.unwrap(), DurationMs(300));
    assert_eq!(answer, Err(WishFailed::Error));
    assert_eq!(placer.report().failure, Some(AiFailure::TimedOut));
    assert!(started.elapsed() < Duration::from_millis(2_000));
}

// covers: REQ-AIPLACE-005
#[test]
fn refusals_and_providers_out_of_reach_are_typed() {
    let refusal = || chat_says_refusal();
    assert_eq!(fails_with(refusal, 5_000), AiFailure::Refused);
    let bad_request = || Reply::Json(400, r#"{"error":{"type":"invalid_request_error"}}"#.into());
    assert_eq!(fails_with(bad_request, 5_000), AiFailure::Refused);
    let overloaded = || Reply::Json(529, r#"{"error":{"type":"overloaded_error"}}"#.into());
    assert_eq!(fails_with(overloaded, 5_000), AiFailure::Unavailable);
    let (dictation, wish) = heard(&["there is no water"]);
    let mut placer = AiPlacer::new(description(dictation.settings()), claude(&nobody()));
    assert_eq!(
        placer.place(&dictation, &wish.unwrap()),
        Err(AiFailure::Unavailable)
    );
}

fn chat_says_refusal() -> Reply {
    let body = json!({"choices": [{"finish_reason": "stop",
        "message": {"role": "assistant", "content": null, "refusal": "I cannot help."}}]});
    Reply::Json(200, body.to_string())
}

// covers: REQ-AIPLACE-007
#[test]
fn no_key_or_heard_word_shows() {
    let model = claude("https://models.example");
    let shown = format!("{model:?}");
    assert!(!shown.contains("never-shown") && shown.contains("redacted"));
    let answer =
        json!({"comments": [value(1, 1, "secretword", false)], "conclusion": [], "side": []});
    let server = Server::start(move |_| claude_says(&answer));
    let (dictation, wish) = heard(&["secretword"]);
    let mut placer = AiPlacer::new(description(dictation.settings()), claude(&server.address));
    placer.place(&dictation, &wish.unwrap()).unwrap();
    let shown = format!("{placer:?} {:?}", placer.report());
    assert!(
        !shown.contains("secretword") && !shown.contains("never-shown"),
        "{shown}"
    );
    for failure in [AiFailure::Broken, AiFailure::Refused, AiFailure::TimedOut] {
        assert!(!failure.to_string().contains("secretword"));
    }
    assert_eq!(
        AnthropicModel::new(
            ModelSettings::new("http://models.example", ANTHROPIC_PATH, "m").unwrap()
        )
        .err(),
        Some(SetupError::PlainHttp)
    );
}

// covers: REQ-AIPLACE-006
#[test]
fn the_driver_falls_back_to_rules_when_the_model_is_out_of_reach() {
    let clock = FakeClock::at(TimeMs(0));
    let heard = ScriptedRecogniser::new(vec![Scripted::text("comments. there is no water")]);
    let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
    recognisers.insert("cloud".to_owned(), Box::new(heard.on(&clock)));
    let description = description(&settings());
    let ai = AiPlacer::new(description.clone(), chat(&nobody()));
    let rules = RulePlace::new(RulePlacer::new(description));
    let place: Box<dyn Place + Send> = Box::new(Fallback::new(ai, rules));
    let world = World {
        recognisers,
        live: None,
        place: Some(place),
        clock: Box::new(clock.clone()),
    };
    let (mut driver, _) = Driver::start(settings(), world);
    let frame = Frame {
        part: PartNo(0),
        part_start: SampleOffset(0),
        offset: Samples(0),
        pcm: vec![1; 16_000],
    };
    driver.command(&Command::Sound(frame));
    let cut = Command::Cut {
        part: PartNo(0),
        part_start: SampleOffset(0),
        length: Samples(16_000),
        voiced: true,
    };
    driver.command(&cut);
    let expected = [
        ("comments", "there is no water"),
        ("instruction", "comments."),
    ];
    assert_eq!(texts_by_field(driver.dictation()), pairs(&expected));
}
