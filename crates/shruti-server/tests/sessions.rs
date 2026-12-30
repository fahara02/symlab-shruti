//! Several clients in one dictation: roles, the host's hook, one speaker, the same events for all,
//! resume after any event, snapshots, slow clients and limits.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::wildcard_enum_match_arm,
    missing_docs,
    unused_results
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use shruti_core::{
    Answer, DurationMs, Event, EventKind, Frame, PartNo, SampleOffset, Samples, Seq,
};
use shruti_server::contract::fixture::{
    Fixture, HEARD, PROFILE, RESUME_SECONDS, cut, focus_on_notes, frame, hub_settings, part_start,
    say,
};
use shruti_server::{
    Caller, ClientCommand, ClientMessage, CloseReason, CountingIds, DictationId, Hello, Hub,
    HubParts, HubSettings, JoinOptions, Refusal, Role, SendError, ServerMessage, Session, Takeover,
    Worlds,
};

fn fixture() -> Fixture {
    fixture_with(hub_settings())
}

fn fixture_with(settings: HubSettings) -> Fixture {
    let fixture = Fixture::new(settings).unwrap();
    for role in [Role::Speaker, Role::Editor, Role::Viewer] {
        fixture.access.allow(role.name(), role);
    }
    fixture
}

fn as_role(role: Role) -> Caller {
    Caller::new(role.name())
}

fn open(fixture: &Fixture) -> Session {
    fixture
        .hub
        .open(&as_role(Role::Speaker), PROFILE, Role::Speaker)
        .unwrap()
}

fn attach(fixture: &Fixture, speaker: &Session, role: Role, received: u64) -> Session {
    try_attach(fixture, speaker.dictation(), role, received).unwrap()
}

fn try_attach(
    fixture: &Fixture,
    dictation: &DictationId,
    role: Role,
    received: u64,
) -> Result<Session, Refusal> {
    let hello = Hello::Attach {
        dictation: dictation.clone(),
        role,
        received: Seq(received),
    };
    fixture.hub.connect(&as_role(role), &hello)
}

fn events(messages: &[ServerMessage]) -> Vec<Event> {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

fn seqs(messages: &[ServerMessage]) -> Vec<u64> {
    events(messages).iter().map(|event| event.seq.0).collect()
}

fn send(session: &Session, ask: u64, command: ClientCommand) -> Result<Answer, SendError> {
    session.send(ClientMessage { ask, command })
}

struct NoWorlds;

impl Worlds for NoWorlds {
    fn make(&self, _settings: &shruti_core::Settings) -> shruti_hear::World {
        shruti_hear::World::new(
            Default::default(),
            Box::new(shruti_hear::FakeClock::default()),
        )
    }
}

// covers: REQ-SERVER-001
#[test]
fn with_no_hook_nobody_gets_in() {
    let parts = HubParts::new(
        hub_settings(),
        Box::new(NoWorlds),
        Box::new(CountingIds::new("d")),
    );
    let (hub, _recovery) = Hub::start(parts).unwrap();
    let caller = Caller::new("anyone");
    for role in [Role::Speaker, Role::Editor, Role::Viewer] {
        assert_eq!(
            hub.open(&caller, PROFILE, role).unwrap_err(),
            Refusal::NotAllowed
        );
    }
    assert_eq!(hub.dictations(), 0);
}

// covers: REQ-SERVER-005, REQ-SERVER-006
#[test]
fn a_speaker_and_an_editor_see_the_same_events_in_order() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let editor = attach(&fixture, &speaker, Role::Editor, 0);
    say(&speaker, 0).unwrap();
    send(&editor, 10, focus_on_notes()).unwrap();
    say(&speaker, 1).unwrap();
    let (heard, seen) = (speaker.pull_all(), editor.pull_all());
    assert_eq!(events(&heard), events(&seen));
    assert_eq!(seqs(&heard), vec![1, 2, 3, 4]);
    let kinds: Vec<_> = events(&seen).iter().map(|event| event.kind.tag()).collect();
    assert_eq!(kinds, vec![1, 3, 8, 3]);
    let answer = |ask| ServerMessage::Answer {
        ask,
        answer: Answer::Taken,
    };
    assert!(seen.contains(&answer(10)) && !heard.contains(&answer(10)));
    assert!(heard.contains(&answer(4)) && !seen.contains(&answer(4)));
}

// covers: REQ-SERVER-005
#[test]
fn a_command_sent_twice_counts_once() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let editor = attach(&fixture, &speaker, Role::Editor, 0);
    assert_eq!(send(&speaker, 1, frame(0)), Ok(Answer::Taken));
    assert_eq!(send(&speaker, 2, frame(0)), Ok(Answer::AlreadyHad));
    send(&speaker, 3, cut(0)).unwrap();
    assert_eq!(send(&speaker, 4, cut(0)), Ok(Answer::AlreadyHad));
    let stop = || ClientCommand::Stop {
        next_part: PartNo(1),
    };
    send(&speaker, 5, stop()).unwrap();
    assert_eq!(send(&speaker, 6, stop()), Ok(Answer::AlreadyHad));
    let phrases = events(&editor.pull_all())
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Phrase(_)))
        .count();
    assert_eq!(phrases, 1);
}

// covers: REQ-SERVER-002
#[test]
fn each_role_sends_only_what_it_may() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let editor = attach(&fixture, &speaker, Role::Editor, 0);
    let viewer = attach(&fixture, &speaker, Role::Viewer, 0);
    let refused = |role| Err(SendError::NotAllowed { role });
    assert_eq!(send(&viewer, 1, frame(0)), refused(Role::Viewer));
    assert_eq!(
        send(&viewer, 2, ClientCommand::Undo { part: None }),
        refused(Role::Viewer)
    );
    assert_eq!(send(&editor, 3, frame(0)), refused(Role::Editor));
    assert_eq!(
        send(&editor, 4, ClientCommand::Pause),
        refused(Role::Editor)
    );
    assert!(
        viewer
            .pull_all()
            .contains(&ServerMessage::NotAllowed { ask: 1 })
    );
    assert!(seqs(&speaker.pull_all()) == vec![1]);
    assert_eq!(send(&editor, 5, focus_on_notes()), Ok(Answer::Taken));
    assert_eq!(send(&speaker, 6, ClientCommand::Pause), Ok(Answer::Taken));
    assert_eq!(viewer.closed(), None);
}

// covers: REQ-SERVER-003
#[test]
fn a_right_withdrawn_ends_the_session_at_its_next_message() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let viewer = attach(&fixture, &speaker, Role::Viewer, 0);
    fixture.access.withdraw(Role::Speaker.name());
    assert_eq!(
        send(&speaker, 1, frame(0)),
        Err(SendError::Closed(CloseReason::Revoked))
    );
    assert_eq!(speaker.closed(), Some(CloseReason::Revoked));
    assert_eq!(
        speaker.pull_all().last(),
        Some(&ServerMessage::Closed(CloseReason::Revoked))
    );
    assert_eq!(seqs(&viewer.pull_all()), vec![1]);
    fixture.hub.revoke(Role::Viewer.name(), viewer.dictation());
    assert_eq!(viewer.closed(), Some(CloseReason::Revoked));
}

// covers: REQ-SERVER-004
#[test]
fn a_second_speaker_is_refused_unless_the_host_lets_it_take_over() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let second = try_attach(&fixture, speaker.dictation(), Role::Speaker, 0);
    assert_eq!(second.unwrap_err(), Refusal::SpeakerPresent);
    let taking_over = fixture_with(HubSettings {
        speaker_takeover: true,
        ..hub_settings()
    });
    let first = open(&taking_over);
    let second = attach(&taking_over, &first, Role::Speaker, 1);
    assert_eq!(first.closed(), Some(CloseReason::Replaced));
    assert_eq!(
        say(&first, 0),
        Err(SendError::Closed(CloseReason::Replaced))
    );
    assert_eq!(say(&second, 0), Ok((Answer::Taken, Answer::Taken)));
}

// covers: REQ-SERVER-007
#[test]
fn a_client_resumes_after_any_event_it_has() {
    let fixture = fixture();
    let speaker = open(&fixture);
    for part in 0..5 {
        say(&speaker, part).unwrap();
    }
    let latest = 6;
    for received in 0..=latest {
        let viewer = attach(&fixture, &speaker, Role::Viewer, received);
        let messages = viewer.pull_all();
        assert!(matches!(
            messages[0],
            ServerMessage::Welcome { latest: Seq(6), .. }
        ));
        let expected: Vec<u64> = (received + 1..=latest).collect();
        assert_eq!(seqs(&messages), expected, "after {received}");
    }
}

// covers: REQ-SERVER-007
#[test]
fn a_gap_the_hub_does_not_send_one_by_one_is_a_snapshot() {
    let fixture = fixture();
    let speaker = open(&fixture);
    for part in 0..20 {
        say(&speaker, part).unwrap();
        drop(speaker.pull_all());
    }
    for received in [0, 21 + 5] {
        let viewer = attach(&fixture, &speaker, Role::Viewer, received);
        let messages = viewer.pull_all();
        assert!(events(&messages).is_empty(), "after {received}");
        let ServerMessage::Snapshot { board, latest, .. } = &messages[1] else {
            panic!("no snapshot after {received}");
        };
        assert_eq!(*latest, Seq(21));
        assert_eq!(board.sources.iter().count(), 20);
    }
    let close = attach(&fixture, &speaker, Role::Viewer, 10);
    assert_eq!(seqs(&close.pull_all()), (11..=21).collect::<Vec<_>>());
}

// covers: REQ-SERVER-012
#[test]
fn a_slow_client_is_closed_and_the_others_go_on() {
    let fixture = fixture_with(HubSettings {
        queue_messages_max: 16,
        resume_events_max: 8,
        ..hub_settings()
    });
    let speaker = open(&fixture);
    let slow = attach(&fixture, &speaker, Role::Viewer, 0);
    let editor = attach(&fixture, &speaker, Role::Editor, 0);
    let woken = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&woken);
    editor.on_ready(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let mut seen = editor.pull_all();
    for part in 0..30 {
        assert_eq!(say(&speaker, part), Ok((Answer::Taken, Answer::Taken)));
        seen.extend(editor.pull_all());
        drop(speaker.pull_all());
    }
    assert_eq!(slow.closed(), Some(CloseReason::TooSlow));
    assert_eq!(slow.pending(), 17);
    assert_eq!(
        slow.pull_all().last(),
        Some(&ServerMessage::Closed(CloseReason::TooSlow))
    );
    assert_eq!(seqs(&seen), (1..=31).collect::<Vec<_>>());
    assert_eq!(editor.closed(), None);
    assert!(woken.load(Ordering::SeqCst) >= 30);
    let again = attach(&fixture, &speaker, Role::Viewer, 31);
    let caught_up = again.pull_all();
    assert_eq!(
        caught_up.len(),
        2,
        "a welcome and the readiness: no event is missing"
    );
    assert!(matches!(caught_up[1], ServerMessage::Readiness(_)));
}

// covers: REQ-SERVER-011
#[test]
fn the_hubs_totals_are_held_and_freed() {
    let fixture = fixture_with(HubSettings {
        dictations_max: 2,
        sessions_max: 2,
        ..hub_settings()
    });
    let first = open(&fixture);
    let _viewer = attach(&fixture, &first, Role::Viewer, 0);
    let third = try_attach(&fixture, first.dictation(), Role::Editor, 0);
    assert_eq!(
        third.unwrap_err(),
        Refusal::OverLimit {
            limit: "sessions_max"
        }
    );
    let _second = open(&fixture);
    let over = fixture
        .hub
        .open(&as_role(Role::Speaker), PROFILE, Role::Speaker);
    assert_eq!(
        over.unwrap_err(),
        Refusal::OverLimit {
            limit: "dictations_max"
        }
    );
    let sound = fixture_with(HubSettings {
        kept_sound_ms_total_max: 100_000,
        ..hub_settings()
    });
    let one = open(&sound);
    assert_eq!(sound.hub.kept_sound_reserved_ms(), 60_000);
    let refused = sound
        .hub
        .open(&as_role(Role::Speaker), PROFILE, Role::Speaker);
    assert_eq!(
        refused.unwrap_err(),
        Refusal::OverLimit {
            limit: "kept_sound_ms_total_max"
        }
    );
    drop(one);
    sound.clock.advance(DurationMs(RESUME_SECONDS * 1000));
    sound.hub.tick();
    assert_eq!(sound.hub.kept_sound_reserved_ms(), 0);
    assert!(
        sound
            .hub
            .open(&as_role(Role::Speaker), PROFILE, Role::Speaker)
            .is_ok()
    );
}

// covers: REQ-SERVER-014
#[test]
fn no_heard_word_shows_in_debug_and_no_sound_in_the_journal() {
    let fixture = fixture();
    let speaker = open(&fixture);
    say(&speaker, 0).unwrap();
    let messages = speaker.pull_all();
    assert!(
        events(&messages)
            .iter()
            .any(|event| matches!(event.kind, EventKind::Phrase(_)))
    );
    let shown = format!("{messages:?} {speaker:?}");
    for word in HEARD.split(' ').filter(|word| word.len() > 3) {
        assert!(!shown.contains(word), "{word} in {shown}");
    }
    assert!(
        fixture.journal.bytes_held() < 16_000,
        "{}",
        fixture.journal.bytes_held()
    );
}

// covers: REQ-SERVER-017
#[test]
fn the_same_speaker_resuming_replaces_its_earlier_session() {
    let fixture = fixture();
    let first = open(&fixture);
    let _messages = first.pull_all();
    let stranger = Caller::new("someone else");
    fixture.access.allow("someone else", Role::Speaker);
    let hello = Hello::Attach {
        dictation: first.dictation().clone(),
        role: Role::Speaker,
        received: Seq(1),
    };
    assert_eq!(
        fixture.hub.connect(&stranger, &hello).unwrap_err(),
        Refusal::SpeakerPresent
    );
    let again = fixture
        .hub
        .connect(&as_role(Role::Speaker), &hello)
        .unwrap();
    assert_eq!(first.closed(), Some(CloseReason::Replaced));
    assert_eq!(say(&again, 0), Ok((Answer::Taken, Answer::Taken)));
}

// covers: REQ-SERVER-018
#[test]
fn a_snapshot_carries_the_cursor() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let focus = shruti_server::contract::fixture::focus_on_notes();
    let _taken = speaker
        .send(ClientMessage {
            ask: 1,
            command: focus,
        })
        .unwrap();
    let viewer = attach(&fixture, &speaker, Role::Viewer, 99);
    let snapshot = viewer
        .pull_all()
        .into_iter()
        .find_map(|message| match message {
            ServerMessage::Snapshot { focus, .. } => Some(focus),
            _ => None,
        });
    assert_eq!(snapshot.unwrap().field.unwrap().0, "notes");
}

// covers: REQ-SERVER-020
#[test]
fn a_service_acts_for_people_only_with_the_right_and_revoking_one_ends_only_theirs() {
    let fixture = fixture();
    fixture.access.allow("service", Role::Speaker);
    fixture.access.allow("service", Role::Viewer);
    let service = Caller::new("service");
    let for_alice = service.clone().acting_for(Some("alice"));
    assert_eq!(
        fixture
            .hub
            .open(&for_alice, PROFILE, Role::Speaker)
            .unwrap_err(),
        Refusal::NotAllowed,
        "no delegate right yet"
    );
    fixture.access.allow_delegation("service");
    let alice = fixture
        .hub
        .open(&for_alice, PROFILE, Role::Speaker)
        .unwrap();
    let hello = Hello::Attach {
        dictation: alice.dictation().clone(),
        role: Role::Viewer,
        received: Seq(0),
    };
    let bob = fixture
        .hub
        .connect(&service.acting_for(Some("bob")), &hello)
        .unwrap();
    fixture.hub.revoke("alice", alice.dictation());
    assert_eq!(alice.closed(), Some(CloseReason::Revoked));
    assert_eq!(bob.closed(), None);
    let shown = format!("{for_alice:?}");
    assert!(
        !shown.contains("alice") && !shown.contains("service"),
        "{shown}"
    );
}

// covers: REQ-SERVER-023
#[test]
fn a_withdrawn_delegate_right_ends_the_session_at_its_next_message() {
    let fixture = fixture();
    fixture.access.allow("service", Role::Speaker);
    fixture.access.allow_delegation("service");
    let for_alice = Caller::new("service").acting_for(Some("alice"));
    let alice = fixture
        .hub
        .open(&for_alice, PROFILE, Role::Speaker)
        .unwrap();
    assert_eq!(say(&alice, 0), Ok((Answer::Taken, Answer::Taken)));
    fixture.access.withdraw_delegation("service");
    let sent = alice.send(ClientMessage {
        ask: 9,
        command: frame(1),
    });
    assert_eq!(sent, Err(SendError::Closed(CloseReason::Revoked)));
    assert_eq!(alice.closed(), Some(CloseReason::Revoked));
}

// covers: REQ-SERVER-024
#[test]
fn each_principal_has_its_own_dictations_and_sessions() {
    let fixture = fixture_with(HubSettings {
        dictations_per_principal_max: 1,
        sessions_per_principal_max: 2,
        ..hub_settings()
    });
    fixture.access.allow("other", Role::Speaker);
    let first = open(&fixture);
    let over = fixture
        .hub
        .open(&as_role(Role::Speaker), PROFILE, Role::Speaker);
    assert_eq!(
        over.unwrap_err(),
        Refusal::OverLimit {
            limit: "dictations_per_principal_max"
        }
    );
    let other = fixture
        .hub
        .open(&Caller::new("other"), PROFILE, Role::Speaker)
        .unwrap();
    fixture.access.allow(Role::Speaker.name(), Role::Viewer);
    let viewer = fixture
        .hub
        .connect(
            &as_role(Role::Speaker),
            &Hello::Attach {
                dictation: other.dictation().clone(),
                role: Role::Viewer,
                received: Seq(0),
            },
        )
        .unwrap();
    let third = fixture.hub.connect(
        &as_role(Role::Speaker),
        &Hello::Attach {
            dictation: first.dictation().clone(),
            role: Role::Viewer,
            received: Seq(0),
        },
    );
    assert_eq!(
        third.unwrap_err(),
        Refusal::OverLimit {
            limit: "sessions_per_principal_max"
        }
    );
    drop(viewer);
    let again = fixture.hub.connect(
        &as_role(Role::Speaker),
        &Hello::Attach {
            dictation: first.dictation().clone(),
            role: Role::Viewer,
            received: Seq(0),
        },
    );
    assert!(again.is_ok(), "a session that left gives its slot back");
}

/// The lease in a session's welcome (its first message).
fn lease_of(session: &Session) -> String {
    match session.pull_all().into_iter().next() {
        Some(ServerMessage::Welcome {
            lease: Some(lease), ..
        }) => lease,
        other => panic!("a welcome with a lease, not {other:?}"),
    }
}

// covers: REQ-SERVER-028
#[test]
fn the_speaker_is_taken_only_when_asked_and_its_lease_resumes_it() {
    let fixture = fixture_with(HubSettings {
        takeover: Takeover::Explicit,
        ..hub_settings()
    });
    let caller = as_role(Role::Speaker);
    let first = open(&fixture);
    let lease = lease_of(&first);
    say(&first, 0).unwrap();
    let hello = Hello::Attach {
        dictation: first.dictation().clone(),
        role: Role::Speaker,
        received: Seq(1),
    };
    // A stale connection of the same caller, without the lease: refused; the speaker stays.
    let stale = fixture.hub.connect(&caller, &hello);
    assert_eq!(stale.err(), Some(Refusal::SpeakerPresent));
    assert_eq!(first.closed(), None);
    // The same speaker with its lease resumes; its old connection is replaced.
    let again = JoinOptions::resuming(lease.clone());
    let resumed = fixture.hub.connect_with(&caller, &hello, &again).unwrap();
    assert_eq!(first.closed(), Some(CloseReason::Replaced));
    assert_eq!(lease_of(&resumed), lease);
    // Asked: it takes over with a new lease, and the old lease resumes nothing.
    let taker = fixture
        .hub
        .connect_with(&caller, &hello, &JoinOptions::taking_over())
        .unwrap();
    assert_eq!(resumed.closed(), Some(CloseReason::Replaced));
    assert_ne!(lease_of(&taker), lease);
    let old = fixture.hub.connect_with(&caller, &hello, &again);
    assert_eq!(old.err(), Some(Refusal::SpeakerPresent));
    // Under `Never`, even asking is refused.
    let never = fixture_with(HubSettings {
        takeover: Takeover::Never,
        ..hub_settings()
    });
    let first = open(&never);
    let hello = Hello::Attach {
        dictation: first.dictation().clone(),
        role: Role::Speaker,
        received: Seq(0),
    };
    let asked = never
        .hub
        .connect_with(&caller, &hello, &JoinOptions::taking_over());
    assert_eq!(asked.err(), Some(Refusal::SpeakerPresent));
}

/// Where a speaker's welcome (its first message) says it goes on.
fn next_of(session: &Session) -> Option<(PartNo, SampleOffset)> {
    match session.pull_all().into_iter().next() {
        Some(ServerMessage::Welcome { next, .. }) => next,
        other => panic!("a welcome, not {other:?}"),
    }
}

// covers: REQ-SERVER-032
#[test]
fn a_speaker_that_takes_over_goes_on_after_every_part_the_hub_saw() {
    let fixture = fixture_with(HubSettings {
        takeover: Takeover::Explicit,
        ..hub_settings()
    });
    let first = open(&fixture);
    assert_eq!(next_of(&first), Some((PartNo(0), SampleOffset(0))));
    say(&first, 0).unwrap();
    // Part 1 has some of its sound and no cut yet when another device takes over.
    let partial = ClientCommand::Sound(Frame {
        part: PartNo(1),
        part_start: part_start(1),
        offset: Samples(0),
        pcm: vec![1; 4_000],
    });
    assert_eq!(send(&first, 9, partial).unwrap(), Answer::Taken);
    let hello = Hello::Attach {
        dictation: first.dictation().clone(),
        role: Role::Speaker,
        received: Seq(0),
    };
    let caller = as_role(Role::Speaker);
    let taker = fixture
        .hub
        .connect_with(&caller, &hello, &JoinOptions::taking_over())
        .unwrap();
    assert_eq!(first.closed(), Some(CloseReason::Replaced));
    assert_eq!(next_of(&taker), Some((PartNo(2), SampleOffset(20_000))));
    // An editor is told nothing of it: it sends no sound.
    let editor = attach(&fixture, &taker, Role::Editor, 0);
    assert_eq!(next_of(&editor), None);
}

// covers: REQ-SERVER-029
#[test]
fn a_service_acting_for_people_counts_each_persons_limits_apart() {
    let fixture = fixture_with(HubSettings {
        dictations_per_principal_max: 1,
        ..hub_settings()
    });
    fixture.access.allow("service", Role::Speaker);
    fixture.access.allow_delegation("service");
    let service = Caller::new("service");
    let alice = service.clone().acting_for(Some("alice"));
    let bob = service.acting_for(Some("bob"));
    let first = fixture.hub.open(&alice, PROFILE, Role::Speaker).unwrap();
    // Alice is at her limit; Bob, behind the same service, has his own.
    let again = fixture.hub.open(&alice, PROFILE, Role::Speaker);
    assert_eq!(
        again.err(),
        Some(Refusal::OverLimit {
            limit: "dictations_per_principal_max"
        })
    );
    let for_bob = fixture.hub.open(&bob, PROFILE, Role::Speaker);
    assert!(for_bob.is_ok(), "each person has their own count");
    drop(first);
}
