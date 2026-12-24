//! Several clients in one dictation: roles, the host's hook, one speaker, the same events for all,
//! resume after any event, snapshots, slow clients and limits.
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

use shruti_core::{Answer, DurationMs, Event, EventKind, PartNo, Seq};
use shruti_server::contract::fixture::{
    Fixture, HEARD, PROFILE, RESUME_SECONDS, cut, focus_on_notes, frame, hub_settings, say,
};
use shruti_server::{
    Caller, ClientCommand, ClientMessage, CloseReason, CountingIds, DictationId, Hello, Hub,
    HubParts, HubSettings, Refusal, Role, SendError, ServerMessage, Session, Worlds,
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
        shruti_hear::World {
            recognisers: Default::default(),
            live: None,
            place: None,
            clock: Box::new(shruti_hear::FakeClock::default()),
        }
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
        let ServerMessage::Snapshot { board, latest } = &messages[1] else {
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
    assert!(again.pull_all().len() == 1);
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
