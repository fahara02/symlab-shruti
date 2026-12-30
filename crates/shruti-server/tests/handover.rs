//! Handing the speaker over between devices: the old speaker sends the rest of its sound before
//! the new one is welcomed; when it cannot in time, the hub holds what it may still have, takes
//! it when it comes back with its lease, and reports what never came as missing.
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

use shruti_core::{
    Answer, DurationMs, EventKind, Frame, Note, PartNo, Readiness, SampleOffset, Samples, Seq,
};
use shruti_server::contract::fixture::{
    Fixture, PROFILE, RESUME_SECONDS, cut, frame, hub_settings, part_start, say,
};
use shruti_server::{
    Caller, ClientCommand, ClientMessage, CloseReason, HANDOVER_WAIT_MS, Hello, HubSettings,
    JoinOptions, Refusal, Role, SendError, ServerMessage, Session, Takeover,
};

fn fixture() -> Fixture {
    let fixture = Fixture::new(HubSettings {
        takeover: Takeover::Explicit,
        ..hub_settings()
    })
    .unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture
}

fn caller() -> Caller {
    Caller::new("speaker")
}

fn handing_over(mut options: JoinOptions) -> JoinOptions {
    options.hands_over = true;
    options
}

/// A speaker that hands over opens a dictation; its lease.
fn open(fixture: &Fixture) -> (Session, String) {
    let hello = Hello::Open {
        profile: PROFILE.to_owned(),
        role: Role::Speaker,
    };
    let options = handing_over(JoinOptions::default());
    let session = fixture
        .hub
        .connect_with(&caller(), &hello, &options)
        .unwrap();
    let lease = match session.pull_all().into_iter().next() {
        Some(ServerMessage::Welcome {
            lease: Some(lease), ..
        }) => lease,
        other => panic!("a welcome with a lease, not {other:?}"),
    };
    (session, lease)
}

fn attach(session: &Session) -> Hello {
    Hello::Attach {
        dictation: session.dictation().clone(),
        role: Role::Speaker,
        received: Seq(0),
    }
}

fn send(session: &Session, ask: u64, command: ClientCommand) -> Result<Answer, SendError> {
    session.send(ClientMessage { ask, command })
}

/// Samples `offset..offset + count` of a part.
fn sound(part: u32, offset: u64, count: usize) -> ClientCommand {
    ClientCommand::Sound(Frame {
        part: PartNo(part),
        part_start: part_start(part),
        offset: Samples(offset),
        pcm: vec![1; count],
    })
}

fn welcome_next(messages: &[ServerMessage]) -> Option<(PartNo, SampleOffset)> {
    match messages.first() {
        Some(ServerMessage::Welcome { next, .. }) => *next,
        other => panic!("a welcome first, not {other:?}"),
    }
}

/// The parts committed, in order, with how they ended: (part, "phrase" with its length, ...).
fn endings(messages: &[ServerMessage]) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for message in messages {
        if let ServerMessage::Event(event) = message {
            match &event.kind {
                EventKind::Phrase(phrase) => {
                    out.push((phrase.part.0, format!("phrase {}", phrase.length.0)));
                }
                EventKind::Discarded { part } => out.push((part.0, "discarded".to_owned())),
                EventKind::Missing(missing) => {
                    out.push((missing.part.0, format!("missing to {}", missing.last.0)));
                }
                _ => {}
            }
        }
    }
    out
}

fn last_readiness(messages: &[ServerMessage]) -> Readiness {
    messages
        .iter()
        .rev()
        .find_map(|message| match message {
            ServerMessage::Readiness(readiness) => Some((**readiness).clone()),
            _ => None,
        })
        .expect("a readiness")
}

fn is_handing_over(messages: &[ServerMessage]) -> bool {
    messages
        .iter()
        .any(|message| matches!(message, ServerMessage::HandingOver { .. }))
}

/// Part 0 said, part 1 half sent, then another device takes over and the old speaker does not
/// answer: the wait ends. The old session, the new one and its first messages.
fn taken_over_while_silent(fixture: &Fixture) -> (Session, String, Session, Vec<ServerMessage>) {
    let (first, lease) = open(fixture);
    say(&first, 0).unwrap();
    assert_eq!(send(&first, 9, sound(1, 0, 8_000)).unwrap(), Answer::Taken);
    let options = handing_over(JoinOptions::taking_over());
    let taker = fixture
        .hub
        .connect_with(&caller(), &attach(&first), &options)
        .unwrap();
    assert!(
        taker.pull_all().is_empty(),
        "no welcome while the old speaker hands over"
    );
    fixture.clock.advance(DurationMs(HANDOVER_WAIT_MS));
    fixture.hub.tick();
    assert_eq!(first.closed(), Some(CloseReason::Replaced));
    let welcome = taker.pull_all();
    (first, lease, taker, welcome)
}

// covers: REQ-SERVER-033
#[test]
fn the_old_speaker_sends_the_rest_of_its_part_before_the_new_one_is_welcomed() {
    let fixture = fixture();
    let (first, _lease) = open(&fixture);
    say(&first, 0).unwrap();
    assert_eq!(send(&first, 9, sound(1, 0, 8_000)).unwrap(), Answer::Taken);
    let options = handing_over(JoinOptions::taking_over());
    let taker = fixture
        .hub
        .connect_with(&caller(), &attach(&first), &options)
        .unwrap();
    assert!(
        taker.pull_all().is_empty(),
        "no welcome while the old speaker hands over"
    );
    assert!(
        is_handing_over(&first.pull_all()),
        "the old speaker is told to hand over"
    );
    // Meanwhile nobody else takes the speaker.
    let third = fixture
        .hub
        .connect_with(&caller(), &attach(&first), &JoinOptions::taking_over());
    assert_eq!(third.err(), Some(Refusal::SpeakerPresent));
    // The old speaker sends the rest of its open part and its cut, then leaves.
    assert_eq!(
        send(&first, 10, sound(1, 8_000, 8_000)).unwrap(),
        Answer::Taken
    );
    assert_eq!(send(&first, 11, cut(1)).unwrap(), Answer::Taken);
    assert_eq!(first.closed(), None);
    drop(first);
    let messages = taker.pull_all();
    assert_eq!(
        welcome_next(&messages),
        Some((PartNo(2), SampleOffset(32_000)))
    );
    let ended = endings(&messages);
    assert!(ended.contains(&(1, "phrase 16000".to_owned())), "{ended:?}");
    // A speaker that did not say it hands over (an older client) is replaced at once.
    let older = fixture.hub.open(&caller(), PROFILE, Role::Speaker).unwrap();
    let plain = fixture
        .hub
        .connect_with(&caller(), &attach(&older), &options)
        .unwrap();
    assert_eq!(older.closed(), Some(CloseReason::Replaced));
    assert!(welcome_next(&plain.pull_all()).is_some());
}

// covers: REQ-SERVER-034
#[test]
fn a_speaker_that_does_not_hand_over_in_time_has_its_parts_held() {
    let fixture = fixture();
    let (_first, _lease, taker, welcome) = taken_over_while_silent(&fixture);
    // Held: part 1 and two after it, and the sound of the wait and a margin (2.5 s).
    assert_eq!(
        welcome_next(&welcome),
        Some((PartNo(4), SampleOffset(64_000)))
    );
    assert_eq!(
        last_readiness(&welcome).awaited,
        Some((PartNo(1), PartNo(3)))
    );
    // The new speaker goes on; the held part is not cut at what arrived and nothing is missing,
    // however long it waits within the hold.
    say(&taker, 4).unwrap();
    say(&taker, 5).unwrap();
    fixture.clock.advance(DurationMs(10_000));
    fixture.hub.tick();
    let messages = taker.pull_all();
    assert!(endings(&messages).is_empty(), "{:?}", endings(&messages));
    let cut_short = messages
        .iter()
        .any(|message| matches!(message, ServerMessage::Note(Note::CutByEngine { .. })));
    assert!(!cut_short, "the held part is not cut at what arrived");
}

// covers: REQ-SERVER-035
#[test]
fn the_replaced_speaker_back_with_its_lease_sends_what_was_held_for_it() {
    let fixture = fixture();
    let (_first, lease, taker, _welcome) = taken_over_while_silent(&fixture);
    say(&taker, 4).unwrap();
    fixture.clock.advance(DurationMs(30_000));
    fixture.hub.tick();
    let back = fixture
        .hub
        .connect_with(&caller(), &attach(&taker), &JoinOptions::resuming(lease))
        .unwrap();
    assert!(
        is_handing_over(&back.pull_all()),
        "it is asked to hand over at once"
    );
    assert_eq!(taker.closed(), None, "the new speaker stays");
    // The rest of its open part under its own number and samples, then the cut.
    assert_eq!(
        send(&back, 1, sound(1, 0, 8_000)).unwrap(),
        Answer::AlreadyHad
    );
    assert_eq!(
        send(&back, 2, sound(1, 8_000, 8_000)).unwrap(),
        Answer::Taken
    );
    assert_eq!(send(&back, 3, cut(1)).unwrap(), Answer::Taken);
    // Nothing outside what is held: the new speaker's parts, sound past the held samples.
    assert!(matches!(
        send(&back, 4, frame(4)),
        Err(SendError::NotAllowed { .. })
    ));
    let past = ClientCommand::Sound(Frame {
        part: PartNo(2),
        part_start: SampleOffset(60_000),
        offset: Samples(0),
        pcm: vec![1; 8_000],
    });
    assert!(matches!(
        send(&back, 5, past),
        Err(SendError::NotAllowed { .. })
    ));
    assert!(matches!(
        send(&back, 6, ClientCommand::Pause),
        Err(SendError::NotAllowed { .. })
    ));
    drop(back);
    fixture.hub.tick();
    let ended = endings(&taker.pull_all());
    let expected: Vec<(u32, String)> = vec![
        (1, "phrase 16000".to_owned()),
        (2, "discarded".to_owned()),
        (3, "discarded".to_owned()),
        (4, "phrase 16000".to_owned()),
    ];
    assert_eq!(ended, expected);
}

// covers: REQ-SERVER-036
#[test]
fn held_parts_that_never_come_are_missing() {
    let fixture = fixture();
    let (_first, _lease, taker, _welcome) = taken_over_while_silent(&fixture);
    say(&taker, 4).unwrap();
    fixture.clock.advance(DurationMs(RESUME_SECONDS * 1_000));
    fixture.hub.tick();
    fixture.clock.advance(DurationMs(2_000));
    fixture.hub.tick();
    fixture.clock.advance(DurationMs(2_000));
    fixture.hub.tick();
    let messages = taker.pull_all();
    let cut_short = messages.iter().any(|message| {
        matches!(
            message,
            ServerMessage::Note(Note::CutByEngine {
                part: PartNo(1),
                ..
            })
        )
    });
    assert!(
        cut_short,
        "the open part is cut at what arrived, and said so"
    );
    let ended = endings(&messages);
    let expected: Vec<(u32, String)> = vec![
        (1, "phrase 8000".to_owned()),
        (2, "missing to 3".to_owned()),
        (4, "phrase 16000".to_owned()),
    ];
    assert_eq!(ended, expected);
    assert_eq!(
        last_readiness(&messages).missing,
        vec![(PartNo(2), PartNo(3))]
    );
}
