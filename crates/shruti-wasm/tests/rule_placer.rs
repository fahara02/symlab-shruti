//! The rule placer through the WebAssembly binding's code path (`Engine::place_by_rules`, which
//! `placeByRules` calls) against `shruti_place::RulePlacer` itself: one dictation driven twice by
//! the same commands, once through the engine's JSON and once as the core's own, must give the
//! same answer, byte for byte, and the core must take it whole.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(clippy::arithmetic_side_effects, missing_docs, unused_results)]

use serde_json::{Value, json};
use shruti_core::{Dictation, Settings, TimeMs, WishAnswer};
use shruti_json::{parse, read_command, read_settings, step_json, wish_answer_json};
use shruti_place::{Description, DescriptionDraft, FieldDescription, RulePlacer};
use shruti_wasm::{Engine, read_description};

/// Two plain fields, a group whose fields repeat in rows, and a field that holds alone.
fn settings() -> String {
    json!({
        "language": "en", "liveWords": false,
        "languages": [{ "code": "en", "scripts": ["latin"],
            "decisive": ["left", "right", "no", "not"] }],
        "recognisers": [{ "name": "local" }],
        "layout": { "fields": [
            { "id": "windows" }, { "id": "pumps" },
            { "id": "panes", "fields": [{ "id": "pane" }, { "id": "size" }] },
            { "id": "side", "holdsAlone": true },
        ] },
    })
    .to_string()
}

fn field(id: &str, title: &str, other_names: &[&str], terms: &[&str]) -> FieldDescription {
    let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    FieldDescription {
        id: id.to_owned(),
        title: title.to_owned(),
        other_names: owned(other_names),
        terms: owned(terms),
    }
}

/// The fields in page order, a group's fields among them.
fn description() -> DescriptionDraft {
    DescriptionDraft {
        fields: vec![
            field(
                "windows",
                "Windows",
                &["the glass"],
                &["window", "glass", "frame"],
            ),
            field("pumps", "Pumps", &[], &["pump", "flow", "valve"]),
            field("pane", "Pane", &[], &["pane"]),
            field("size", "Size", &["how big"], &["wide", "tall"]),
        ],
    }
}

/// A description as the JavaScript side writes it.
fn description_json(draft: &DescriptionDraft) -> String {
    let fields = draft.fields.iter().map(|field| {
        json!({ "id": field.id, "title": field.title, "otherNames": field.other_names,
            "terms": field.terms })
    });
    json!({ "fields": fields.collect::<Vec<Value>>() }).to_string()
}

fn wish(step: &Value, kind: &str) -> Option<Value> {
    let wishes = step["wishes"].as_array()?;
    wishes.iter().find(|wish| wish["kind"] == kind).cloned()
}

/// One dictation twice: through the binding's engine, and as the core's own.
struct Twin {
    engine: Engine,
    dictation: Dictation,
    part: u32,
    at: u64,
    place: Option<Value>,
}

impl Twin {
    fn start() -> Twin {
        let text = settings();
        let (engine, first) = Engine::start(&text, 0).unwrap();
        let draft = read_settings(&parse(&text, "settings").unwrap(), "settings").unwrap();
        let (dictation, step) = Dictation::start(Settings::check(&draft).unwrap(), TimeMs(0));
        assert_eq!(first, step_json(&step).to_string());
        Twin {
            engine,
            dictation,
            part: 0,
            at: 0,
            place: None,
        }
    }

    /// Runs one command on both; their steps must be the same JSON.
    fn run(&mut self, command: &Value) -> Value {
        self.at += 100;
        let ours = self.engine.step(self.at, &command.to_string()).unwrap();
        let read = read_command(command, "command").unwrap();
        let theirs = step_json(&self.dictation.step(TimeMs(self.at), &read)).to_string();
        assert_eq!(ours, theirs);
        let step: Value = serde_json::from_str(&ours).unwrap();
        if let Some(place) = wish(&step, "place") {
            self.place = Some(place);
        }
        step
    }

    /// Hears `text` as a part of its own.
    fn say(&mut self, text: &str) {
        let part = self.part;
        self.part += 1;
        let start = u64::from(part) * 100_000;
        let pcm: Vec<i64> = (1..=16_000).map(|sample| (sample % 300) | 1).collect();
        let sound = json!({ "kind": "sound", "part": part, "partStart": start, "offset": 0,
            "pcm": pcm });
        self.run(&sound);
        let cut = json!({ "kind": "cut", "part": part, "partStart": start, "length": 16_000 });
        let cut = self.run(&cut);
        let hear = wish(&cut, "hear").expect("a hear wish after the cut");
        let heard = json!({ "kind": "result", "wish": hear["id"],
            "answer": { "kind": "heard", "text": text } });
        self.run(&heard);
    }

    /// The rule placer's answer to `wish`, both ways; they must be the same text.
    fn answer_to(&self, wish: &Value, draft: &DescriptionDraft) -> String {
        let wish = wish.to_string();
        let ours = self.engine.place_by_rules(&wish, &description_json(draft));
        let ours = ours.unwrap();
        let checked = Description::check(draft, self.dictation.settings()).unwrap();
        let proposal = RulePlacer::new(checked).propose(&self.dictation);
        let theirs = wish_answer_json(&WishAnswer::Placed(proposal)).to_string();
        assert_eq!(ours, theirs);
        ours
    }

    /// Answers the last place wish by rules on both; the core must take it with no refusal.
    fn place(&mut self, draft: &DescriptionDraft) -> Value {
        let wish = self.place.take().expect("a place wish");
        let answer: Value = serde_json::from_str(&self.answer_to(&wish, draft)).unwrap();
        let result = json!({ "kind": "result", "wish": wish["id"], "answer": answer });
        let step = self.run(&result);
        assert_eq!(step["answer"]["kind"], "taken", "{step}");
        let failures = step["failures"].as_array().unwrap();
        assert!(failures.is_empty(), "{step}");
        let board = self.board();
        assert!(board["leftOut"].as_array().unwrap().is_empty(), "{board}");
        answer
    }

    fn board(&self) -> Value {
        serde_json::from_str(&self.engine.board()).unwrap()
    }

    /// `(place, text)` of every item, with the field and row for a field.
    fn items(&self) -> Vec<(String, String)> {
        let board = self.board();
        let items = board["items"].as_array().unwrap().iter().map(|item| {
            let place = &item["place"];
            let at = match place["kind"].as_str().unwrap() {
                "field" => format!("{}/{}", place["field"].as_str().unwrap(), place["row"]),
                kind => kind.to_owned(),
            };
            (at, item["text"].as_str().unwrap().to_owned())
        });
        items.collect()
    }
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = expected
        .iter()
        .map(|(at, text)| ((*at).to_owned(), (*text).to_owned()));
    owned.collect()
}

// covers: REQ-PLACE-006
#[test]
fn spoken_headings_place_the_same_through_the_binding() {
    let mut twin = Twin::start();
    twin.say("Windows. two are cracked. Pumps: flow is low.");
    twin.place(&description());
    let expected = [
        ("instruction", "Windows."),
        ("windows/0", "two are cracked."),
        ("instruction", "Pumps:"),
        ("pumps/0", "flow is low."),
    ];
    assert_eq!(twin.items(), pairs(&expected));
}

// covers: REQ-PLACE-006
#[test]
fn terms_ties_and_words_nothing_points_to_place_the_same() {
    let mut twin = Twin::start();
    twin.say("the glass is clean.");
    twin.say("a valve and a frame.");
    twin.say("flow and valve near the window.");
    twin.say("nothing to add");
    twin.place(&description());
    let expected = [
        ("windows/0", "the glass is clean. a valve and a frame."),
        ("pumps/0", "flow and valve near the window."),
        ("notPlaced", "nothing to add"),
    ];
    assert_eq!(twin.items(), pairs(&expected));
}

// covers: REQ-PLACE-006
#[test]
fn group_rows_and_the_cursor_place_the_same() {
    let mut twin = Twin::start();
    twin.run(&json!({ "kind": "focus", "field": "size", "row": 2 }));
    twin.say("about one metre.");
    twin.say("the pane is fine.");
    twin.place(&description());
    let expected = [
        ("size/2", "about one metre."),
        ("pane/2", "the pane is fine."),
    ];
    assert_eq!(twin.items(), pairs(&expected));
    let board = twin.board();
    assert_eq!(board["items"][0]["certainty"], "toConfirm");
    twin.run(&json!({ "kind": "focus", "field": "pumps", "only": true }));
    twin.say("the glass is clean.");
    twin.place(&description());
    // "Only here" takes every word the rules may place, the earlier ones too.
    let only = [(
        "pumps/0",
        "about one metre. the pane is fine. the glass is clean.",
    )];
    assert_eq!(twin.items(), pairs(&only));
}

// covers: REQ-PLACE-006
#[test]
fn kept_items_and_the_persons_words_place_the_same() {
    let mut twin = Twin::start();
    twin.say("the pump is loud.");
    twin.place(&description());
    twin.say("the frame is bent.");
    let answer = twin.place(&description());
    assert_eq!(answer["items"][0]["keep"], twin.board()["items"][0]["id"]);
    let first = twin.board()["items"][0]["id"].clone();
    twin.run(&json!({ "kind": "edited", "items": [first] }));
    twin.say("flow is low.");
    let answer = twin.place(&description());
    let keeps: Vec<&Value> = answer["items"].as_array().unwrap().iter().collect();
    assert!(keeps.iter().all(|item| item["keep"] != first), "{answer}");
    let board = twin.board();
    assert_eq!(board["items"][0]["owner"], "person");
}

// covers: REQ-PLACE-006
#[test]
fn an_empty_board_and_an_empty_description_answer_the_same() {
    let twin = Twin::start();
    let wish = json!({ "kind": "place", "id": { "epoch": 0, "number": 0 }, "ownerRevision": 0,
        "until": 0, "refused": null });
    let answer = twin.answer_to(&wish, &description());
    assert_eq!(answer, r#"{"forms":[],"items":[],"kind":"placed"}"#);
    let mut twin = Twin::start();
    twin.say("two panes are cracked.");
    let wish = twin.place.clone().unwrap();
    let answer = twin.answer_to(&wish, &DescriptionDraft::default());
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answer["items"][0]["place"]["kind"], "notPlaced");
}

// covers: REQ-PLACE-006
#[test]
fn a_description_reads_as_the_crate_draft() {
    let text = r#"{ "fields": [
        { "id": "windows", "title": "Windows", "otherNames": ["the glass"],
          "terms": ["window", "glass", "frame"] },
        { "id": "pumps", "title": "Pumps", "terms": ["pump", "flow", "valve"] },
        { "id": "pane", "title": "Pane", "otherNames": null, "terms": ["pane"] },
        { "id": "size", "title": "Size", "otherNames": ["how big"], "terms": ["wide", "tall"] }
    ] }"#;
    let read = read_description(&parse(text, "description").unwrap(), "description");
    assert_eq!(read.unwrap(), description());
    let bare = read_description(&json!({ "fields": [{ "id": "notes" }] }), "description");
    assert_eq!(bare.unwrap().fields, vec![field("notes", "", &[], &[])]);
}

// covers: REQ-PLACE-006
#[test]
fn a_wrong_wish_or_description_is_a_problem_naming_every_fault() {
    let mut twin = Twin::start();
    twin.say("two panes are cracked.");
    let wish = twin.place.clone().unwrap().to_string();
    let fields = description_json(&description());
    let problem = |wish: &str, description: &str| {
        let answer = twin.engine.place_by_rules(wish, description);
        answer.unwrap_err().to_string()
    };
    let forget = r#"{ "kind": "forget", "id": { "epoch": 0, "number": 0 } }"#;
    assert_eq!(
        problem(forget, &fields),
        "wish.kind: expected \"place\": a place wish"
    );
    assert!(problem("{", &fields).starts_with("wish: not valid JSON"));
    let extra = json!({ "fields": [{ "id": "windows", "heading": "Windows" }] }).to_string();
    let message = problem(&wish, &extra);
    assert!(
        message.starts_with("description.fields[0]: unknown key"),
        "{message}"
    );
    let long = "one two three four five six seven";
    let wrong = json!({ "fields": [
        { "id": "panes" }, { "id": "windows" }, { "id": "windows" },
        { "id": "pumps", "terms": [long] }, { "id": "doors" },
    ] });
    let message = problem(&wish, &wrong.to_string());
    let expected = "description: not valid: \
        fields[0]: not a field of the layout that takes words; \
        fields[2]: the field is described twice; \
        fields[3]: a heading or term of more than 6 words; \
        fields[4]: not a field of the layout that takes words";
    assert_eq!(message, expected);
}
