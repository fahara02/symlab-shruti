//! Draining before a stop: new dictations and sessions are refused as draining, every session
//! ends with goAway, and the dictations stay.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results
)]

use shruti_core::Seq;
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings, say};
use shruti_server::{Caller, CloseReason, Hello, Refusal, Role, ServerMessage};

// covers: REQ-SERVER-031
#[test]
fn a_draining_hub_says_go_away_last_and_refuses_new_sessions() {
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let speaker = fixture
        .hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    say(&speaker, 0).unwrap();
    let dictation = speaker.dictation().clone();
    fixture.hub.drain(1_500);
    assert!(fixture.hub.draining());
    assert_eq!(fixture.hub.busy(), 0);
    let messages = speaker.pull_all();
    assert_eq!(
        messages.last(),
        Some(&ServerMessage::GoAway {
            retry_after_ms: 1_500
        })
    );
    assert_eq!(speaker.closed(), Some(CloseReason::Draining));
    let refused = Refusal::Draining {
        retry_after_ms: 1_500,
    };
    let open = fixture
        .hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker);
    assert_eq!(open.err(), Some(refused));
    let attach = Hello::Attach {
        dictation: dictation.clone(),
        role: Role::Speaker,
        received: Seq(0),
    };
    let again = fixture.hub.connect(&Caller::new("speaker"), &attach);
    assert_eq!(again.err(), Some(refused));
    let unattended = fixture.hub.open_unattended(PROFILE, "host");
    assert_eq!(unattended.err(), Some(refused));
    assert_eq!(fixture.hub.dictation_ids(), vec![dictation]);
}
