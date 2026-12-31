//! What a host does without a session: open for a person, read and ack the committed events,
//! end with its reason, and the hold that waits for its acks.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use shruti_core::{DurationMs, EventKind, Seq};
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings, say};
use shruti_server::{
    Caller, CloseReason, DictationId, Hello, HubSettings, Role, ServerMessage, Session,
};

const HOLD_MS: u64 = 60_000;

fn fixture() -> Fixture {
    let fixture = Fixture::new(HubSettings {
        commit_hold_ms: HOLD_MS,
        ..hub_settings()
    })
    .unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture
}

fn speak(fixture: &Fixture, id: &DictationId) -> Session {
    let hello = Hello::Attach {
        dictation: id.clone(),
        role: Role::Speaker,
        received: Seq(0),
    };
    fixture
        .hub
        .connect(&Caller::new("speaker"), &hello)
        .unwrap()
}

// covers: REQ-SERVER-030
#[test]
fn a_host_opens_reads_acks_and_ends_and_unacked_events_wait_for_the_hold() {
    let fixture = fixture();
    let id = fixture.hub.open_unattended(PROFILE, "owner-1").unwrap();
    let status = fixture.hub.status(&id).unwrap();
    assert_eq!(
        (status.sessions, status.owner.as_deref()),
        (0, Some("owner-1"))
    );
    let speaker = speak(&fixture, &id);
    say(&speaker, 0).unwrap();
    say(&speaker, 1).unwrap();
    let events = fixture.hub.events_after(&id, Seq(0), 1_000).unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Phrase(_))),
        "the phrases are there to store"
    );
    let latest = fixture.hub.status(&id).unwrap().latest;
    assert_eq!(events.last().map(|event| event.seq), Some(latest));
    // Acked up to 2: a pull starts after it.
    assert!(fixture.hub.ack(&id, Seq(2)));
    let after = fixture.hub.events_after(&id, Seq(0), 1_000).unwrap();
    assert_eq!(after.first().map(|event| event.seq), Some(Seq(3)));
    fixture.hub.ack(&id, Seq(1));
    assert_eq!(
        fixture.hub.status(&id).unwrap().acked,
        Seq(2),
        "an ack never goes back"
    );
    // The host ends it with its reason.
    assert!(fixture.hub.end_for(&id, Some("sessionClosed")));
    let last = speaker.pull_all().into_iter().last();
    assert_eq!(
        last,
        Some(ServerMessage::ClosedFor {
            reason: CloseReason::Revoked,
            detail: "sessionClosed".to_owned()
        })
    );
    // Unacked events keep it, within the hold.
    fixture.hub.tick();
    assert!(fixture.hub.status(&id).unwrap().ended);
    fixture.clock.advance(DurationMs(HOLD_MS + 1));
    fixture.hub.tick();
    assert!(
        fixture.hub.status(&id).is_none(),
        "gone once the hold is over"
    );
    let lost = fixture.hub.take_lost();
    assert_eq!(lost.len(), 1);
    assert_eq!((lost[0].from, lost[0].to), (Seq(3), latest));
    assert!(lost[0].phrases >= 1 && lost[0].words >= 1);
    assert!(fixture.hub.take_lost().is_empty(), "reported once");
}

// covers: REQ-SERVER-030
#[test]
fn a_dictation_acked_in_full_goes_at_once_and_nothing_is_lost() {
    let fixture = fixture();
    let id = fixture.hub.open_unattended(PROFILE, "owner-2").unwrap();
    let speaker = speak(&fixture, &id);
    say(&speaker, 0).unwrap();
    let latest = fixture.hub.status(&id).unwrap().latest;
    fixture.hub.ack(&id, latest);
    fixture.hub.end_for(&id, None);
    fixture.hub.tick();
    assert!(fixture.hub.status(&id).is_none());
    assert!(fixture.hub.take_lost().is_empty());
}
