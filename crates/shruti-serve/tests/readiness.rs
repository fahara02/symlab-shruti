//! The ready-to-sign summary a client shows comes from the core (`Dictation::readiness`), sent by
//! the hub as a `readiness` message, never worked out in the page: after a dictation with a
//! question open, and after the question is answered, the last summary a client got equals the
//! core's readiness of the same events, in the JSON the console reads.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use shruti_core::{
    Dictation, Event, FieldDraft, LanguageDraft, LayoutDraft, QuestionId, RecogniserDraft, Reply,
    Script, SettingsDraft, TimeMs,
};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{FakeClock, Recognise, World};
use shruti_json::readiness_json;
use shruti_serve::json::server_json;
use shruti_server::contract::fixture::{AccessList, cut, frame};
use shruti_server::{
    Caller, ClientCommand, ClientMessage, CountingIds, Hub, HubParts, HubSettings, Profile, Role,
    ServerMessage, Session, Worlds,
};

const PROFILE: &str = "notes";

/// Two recognisers that differ in a side: every phrase raises a question.
struct TwoHearings;

impl Worlds for TwoHearings {
    fn make(&self, _settings: &shruti_core::Settings) -> World {
        let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        for (name, text) in [("first", "the left door"), ("second", "the right door")] {
            let recogniser = ScriptedRecogniser::new(vec![Scripted::text(text)]);
            recognisers.insert(name.to_owned(), Box::new(recogniser));
        }
        World {
            recognisers,
            live: None,
            place: None,
            clock: Box::new(FakeClock::default()),
        }
    }
}

fn hub() -> Hub {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = vec!["left".to_owned(), "right".to_owned()];
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![
            RecogniserDraft::new("first"),
            RecogniserDraft::new("second"),
        ],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        second_hearing: true,
        live_words: false,
        placement: false,
        ..SettingsDraft::default()
    };
    let mut profiles = BTreeMap::new();
    profiles.insert(PROFILE.to_owned(), Profile::from_draft(&draft).unwrap());
    let settings = HubSettings {
        profiles,
        ..HubSettings::default()
    };
    let access = AccessList::default();
    access.allow("speaker", Role::Speaker);
    let mut parts = HubParts::new(
        settings,
        Box::new(TwoHearings),
        Box::new(CountingIds::new("d")),
    );
    parts.clock = Arc::new(FakeClock::at(TimeMs(1_000)));
    parts.authorise = Arc::new(access);
    Hub::start(parts).unwrap().0
}

fn send(session: &Session, ask: u64, command: ClientCommand) {
    session.send(ClientMessage { ask, command }).unwrap();
}

/// The events a client got, and the last readiness, as the console reads it.
fn read(messages: &[ServerMessage], events: &mut Vec<Event>, last: &mut Option<Value>) {
    for message in messages {
        match message {
            ServerMessage::Event(event) => events.push(event.clone()),
            ServerMessage::Readiness(_) => {
                *last = Some(server_json(message)["readiness"].clone());
            }
            _ => {}
        }
    }
}

/// The core's own readiness of the events a client has.
fn core_readiness(events: &[Event]) -> Value {
    let (dictation, _step) = Dictation::rebuild(events.to_vec(), TimeMs(2_000)).unwrap();
    readiness_json(&dictation.readiness())
}

// covers: REQ-SERVER-021
#[test]
fn the_console_shows_the_cores_readiness_with_a_question_open_and_answered() {
    let hub = hub();
    let session = hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    let (mut events, mut last) = (Vec::new(), None);
    read(&session.pull_all(), &mut events, &mut last);
    assert_eq!(
        last.as_ref().unwrap()["ready"],
        true,
        "a new dictation is ready"
    );
    send(&session, 1, frame(0));
    send(&session, 2, cut(0));
    read(&session.pull_all(), &mut events, &mut last);
    let open = last.clone().unwrap();
    assert_eq!(open["questions"], serde_json::json!([0]), "{open}");
    assert_eq!(open["ready"], false);
    assert_eq!(open, core_readiness(&events));
    let answer = ClientCommand::Answer {
        question: QuestionId(0),
        reply: Reply::Choose(0),
    };
    send(&session, 3, answer);
    read(&session.pull_all(), &mut events, &mut last);
    let answered = last.unwrap();
    assert_eq!(answered["questions"], serde_json::json!([]), "{answered}");
    assert_eq!(answered, core_readiness(&events));
}

// covers: REQ-SERVER-021
#[test]
fn the_console_shows_the_readiness_message_and_works_out_none_itself() {
    let page = include_str!("../console/index.html");
    assert!(page.contains(r#"if (value.kind === "readiness") readiness(value.readiness);"#));
    assert!(
        !page.contains("function summary()"),
        "no summary of its own"
    );
}
