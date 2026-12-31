//! A part's speakers, as the hub's edge gives them: sent to every session after the phrase, not
//! numbered, kept per part and sent again to a session that attaches; never for a dictation
//! that is gone.
#![cfg(feature = "contract")]
#![allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use shruti_core::{PartNo, Permille, Seq};
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings, say};
use shruti_server::{
    Caller, Delivered, DictationId, Hello, Person, Role, ServerMessage, Speakers, WordTurn,
};

fn speakers_of(part: u32, speaker: u32) -> Speakers {
    Speakers::new(
        PartNo(part),
        Some(speaker),
        vec![WordTurn::new((0, 3), speaker, Permille::new(1_000))],
        vec![Person::new(speaker, Some("interviewer".to_owned()), None)],
    )
}

fn speakers_in(messages: &[ServerMessage]) -> Vec<Speakers> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Speakers(speakers) => Some((**speakers).clone()),
            _ => None,
        })
        .collect()
}

// covers: REQ-SPEAKERS-006
#[test]
fn speakers_go_to_every_session_unnumbered_and_again_to_one_that_attaches() {
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture.access.allow("viewer", Role::Viewer);
    let speaker = fixture
        .hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    say(&speaker, 0).unwrap();
    say(&speaker, 1).unwrap();
    let id = speaker.dictation().clone();
    let before = speaker.pull_all();
    let latest = before
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => Some(event.seq),
            _ => None,
        })
        .max()
        .unwrap();
    assert_eq!(
        fixture.hub.speakers(&id, speakers_of(0, 1)),
        Delivered::Sent
    );
    assert_eq!(
        fixture.hub.speakers(&id, speakers_of(1, 2)),
        Delivered::Sent
    );
    // A later word of part 0 replaces what was kept for it.
    assert_eq!(
        fixture.hub.speakers(&id, speakers_of(0, 3)),
        Delivered::Sent
    );
    let got = speaker.pull_all();
    assert_eq!(speakers_in(&got).len(), 3);
    assert!(
        got.iter()
            .all(|message| !matches!(message, ServerMessage::Event(_))),
        "speakers are no event"
    );
    let events = fixture.hub.events_after(&id, Seq(0), 1_000).unwrap();
    assert_eq!(
        events.last().map(|event| event.seq),
        Some(latest),
        "not numbered"
    );
    let attach = Hello::Attach {
        dictation: id.clone(),
        role: Role::Viewer,
        received: Seq(0),
    };
    let viewer = fixture
        .hub
        .connect(&Caller::new("viewer"), &attach)
        .unwrap();
    let caught_up = viewer.pull_all();
    let kept = speakers_in(&caught_up);
    assert_eq!(
        kept,
        vec![speakers_of(0, 3), speakers_of(1, 2)],
        "the last of each part"
    );
    let last_event = caught_up
        .iter()
        .rposition(|message| matches!(message, ServerMessage::Event(_)))
        .unwrap();
    let first_speakers = caught_up
        .iter()
        .position(|message| matches!(message, ServerMessage::Speakers(_)))
        .unwrap();
    assert!(
        first_speakers > last_event,
        "after the events they are about"
    );
    let unknown = DictationId::parse("no-such-dictation").unwrap();
    assert_eq!(
        fixture.hub.speakers(&unknown, speakers_of(0, 1)),
        Delivered::Gone
    );
    let weak = fixture.hub.downgrade();
    assert!(weak.upgrade().is_some());
}
