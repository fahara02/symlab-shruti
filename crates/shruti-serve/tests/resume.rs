//! A client whose connection dropped attaches again after the last event it has and gets exactly
//! the events after it: over WebSocket and gRPC with a new session (`receivedSeq`), and over
//! server-sent events with `Last-Event-ID` on the same session.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm
)]

mod harness;

use harness::client::{Client, Kind, connect};
use harness::net::{Target, Version};
use harness::server::{runtime, start};
use shruti_core::Seq;
use shruti_server::contract::fixture::{Fixture, PROFILE, cut, frame, hub_settings, profile};
use shruti_server::{ClientMessage, DictationId, Hello, Role, ServerMessage};

fn say(client: &mut Client, handle: &tokio::runtime::Handle, part: u32) {
    let ask = u64::from(part) * 2;
    handle.block_on(client.send_async(ClientMessage {
        ask: ask + 1,
        command: frame(part),
    }));
    handle.block_on(client.send_async(ClientMessage {
        ask: ask + 2,
        command: cut(part),
    }));
}

fn seqs(messages: &[ServerMessage]) -> Vec<u64> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => Some(event.seq.0),
            _ => None,
        })
        .collect()
}

fn dictation_of(messages: &[ServerMessage]) -> DictationId {
    messages
        .iter()
        .find_map(|message| match message {
            ServerMessage::Welcome { dictation, .. } => Some(dictation.clone()),
            _ => None,
        })
        .unwrap()
}

/// Opens as speaker, says two parts, lets a viewer read, drops it, says two more, and resumes.
fn resumes(kind: Kind, version: Version) {
    let runtime = runtime();
    let handle = runtime.handle().clone();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture.access.allow("viewer", Role::Viewer);
    let server = start(&runtime, &fixture.hub, false);
    let target = Target {
        address: server.address,
        version,
        tls: false,
    };
    let known = vec![profile().unwrap().settings().clone()];
    let open = Hello::Open {
        profile: PROFILE.to_owned(),
        role: Role::Speaker,
    };
    let mut speaker = handle
        .block_on(connect(kind, target, "speaker", &open, &known))
        .unwrap();
    say(&mut speaker, &handle, 0);
    say(&mut speaker, &handle, 1);
    let dictation = dictation_of(&handle.block_on(speaker.receive_async()));
    let attach = |received| Hello::Attach {
        dictation: dictation.clone(),
        role: Role::Viewer,
        received,
    };
    let mut viewer = handle
        .block_on(connect(kind, target, "viewer", &attach(Seq(0)), &known))
        .unwrap();
    let first = seqs(&handle.block_on(viewer.receive_async()));
    let had = *first.last().unwrap();
    assert_eq!(first, (1..=had).collect::<Vec<u64>>());
    say(&mut speaker, &handle, 2);
    say(&mut speaker, &handle, 3);
    let latest = *seqs(&handle.block_on(speaker.receive_async()))
        .last()
        .unwrap();
    let rest = if kind == Kind::Sse {
        handle.block_on(viewer.resume_stream(had));
        let messages = handle.block_on(viewer.receive_async());
        assert!(matches!(
            messages.first(),
            Some(ServerMessage::Welcome { .. })
        ));
        seqs(&messages)
    } else {
        viewer.abandon();
        let mut again = handle
            .block_on(connect(kind, target, "viewer", &attach(Seq(had)), &known))
            .unwrap();
        seqs(&handle.block_on(again.receive_async()))
    };
    assert_eq!(
        rest,
        ((had + 1)..=latest).collect::<Vec<u64>>(),
        "{kind:?} {version:?}"
    );
}

// covers: REQ-SERVE-003
#[test]
fn a_websocket_client_resumes_after_a_dropped_connection() {
    resumes(Kind::Ws, Version::One);
}

// covers: REQ-SERVE-003
#[test]
fn a_grpc_client_resumes_after_a_dropped_connection() {
    resumes(Kind::Grpc, Version::Two);
}

// covers: REQ-SERVE-003
#[test]
fn a_server_sent_events_stream_resumes_with_last_event_id() {
    resumes(Kind::Sse, Version::One);
    resumes(Kind::Sse, Version::Two);
}

// covers: REQ-SERVE-010
#[test]
fn a_long_polling_client_resumes_after_a_dropped_connection() {
    resumes(Kind::Poll, Version::One);
}

/// A recogniser that takes a while, as a real one does.
struct Slow;

impl shruti_hear::Recognise for Slow {
    fn hear(
        &mut self,
        request: &shruti_hear::Request<'_>,
    ) -> Result<shruti_hear::Heard, shruti_hear::HearFailure> {
        shruti_hear::refuse_empty(request)?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        Ok(shruti_hear::Heard {
            text: shruti_core::Spoken::new("slow words".to_owned()),
            confidence: None,
        })
    }
}

/// Every dictation hears slowly.
struct SlowWorlds;

impl shruti_server::Worlds for SlowWorlds {
    fn make(&self, _settings: &shruti_core::Settings) -> shruti_hear::World {
        let mut recognisers: std::collections::BTreeMap<
            String,
            Box<dyn shruti_hear::Recognise + Send>,
        > = std::collections::BTreeMap::new();
        recognisers.insert("local".to_owned(), Box::new(Slow));
        shruti_hear::World {
            recognisers,
            live: None,
            place: None,
            clock: Box::new(shruti_hear::SystemClock::new()),
        }
    }
}

// covers: REQ-SERVE-011
#[test]
fn a_speaker_resuming_while_its_command_still_runs_is_not_refused() {
    let runtime = runtime();
    let handle = runtime.handle().clone();
    let access = shruti_server::contract::fixture::AccessList::default();
    access.allow("speaker", Role::Speaker);
    let ids = Box::new(shruti_server::CountingIds::new("d"));
    let mut parts = shruti_server::HubParts::new(hub_settings(), Box::new(SlowWorlds), ids);
    parts.authorise = std::sync::Arc::new(access);
    let (hub, _recovery) = shruti_server::Hub::start(parts).unwrap();
    let server = start(&runtime, &hub, false);
    let target = Target {
        address: server.address,
        version: Version::One,
        tls: false,
    };
    let known = vec![profile().unwrap().settings().clone()];
    let open = Hello::Open {
        profile: PROFILE.to_owned(),
        role: Role::Speaker,
    };
    let mut speaker = handle
        .block_on(connect(Kind::Sse, target, "speaker", &open, &known))
        .unwrap();
    handle.block_on(speaker.send_async(ClientMessage {
        ask: 1,
        command: frame(0),
    }));
    let session = speaker.session_id().unwrap();
    let slow_cut = handle.spawn(async move {
        let mut http = harness::net::Http::new(target).await;
        let body = harness::encode::command_json(&ClientMessage {
            ask: 2,
            command: cut(0),
        });
        let path = format!("/v1/sessions/{session}/commands");
        http.send(
            "POST",
            &path,
            "speaker",
            body.to_string().into_bytes(),
            None,
        )
        .await
        .status()
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    handle.block_on(speaker.resume_stream(1));
    assert_eq!(handle.block_on(slow_cut).unwrap(), 200);
    let messages = handle.block_on(speaker.receive_async());
    assert!(matches!(
        messages.first(),
        Some(ServerMessage::Welcome {
            role: Role::Speaker,
            ..
        })
    ));
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, ServerMessage::Closed(_)))
    );
}
