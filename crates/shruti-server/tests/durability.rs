//! The journal: written before clients see anything, rebuilt after a crash, deleted on expiry, and
//! a failing or damaged journal ends or drops its dictation. The contract suite passes in process.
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
use std::sync::atomic::{AtomicBool, Ordering};

use shruti_core::{Answer, DurationMs, EventKind, Note, PartNo, Samples, Seq};
use shruti_server::contract::fixture::{
    Fixture, PROFILE, RESUME_SECONDS, cut, frame, hub_settings, say,
};
use shruti_server::contract::{InProcess, check};
use shruti_server::{
    Caller, ClientMessage, CloseReason, DictationId, Hello, Journal, JournalError, MemoryJournal,
    RecoveryFault, Refusal, Role, SendError, ServerMessage, Session,
};

fn allow_all(fixture: &Fixture) {
    for role in [Role::Speaker, Role::Editor, Role::Viewer] {
        fixture.access.allow(role.name(), role);
    }
}

fn fixture() -> Fixture {
    let fixture = Fixture::new(hub_settings()).unwrap();
    allow_all(&fixture);
    fixture
}

fn restart(before: &Fixture) -> Fixture {
    let fixture =
        Fixture::on(hub_settings(), before.journal.clone(), before.clock.clone()).unwrap();
    allow_all(&fixture);
    fixture
}

fn open(fixture: &Fixture) -> Session {
    fixture
        .hub
        .open(&Caller::new(Role::Speaker.name()), PROFILE, Role::Speaker)
        .unwrap()
}

fn attach(
    fixture: &Fixture,
    id: &DictationId,
    role: Role,
    received: u64,
) -> Result<Session, Refusal> {
    fixture.hub.connect(
        &Caller::new(role.name()),
        &Hello::Attach {
            dictation: id.clone(),
            role,
            received: Seq(received),
        },
    )
}

fn last_seq(messages: &[ServerMessage]) -> u64 {
    messages
        .iter()
        .filter_map(|message| match message {
            ServerMessage::Event(event) => Some(event.seq.0),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

// covers: REQ-SERVER-009
#[test]
fn after_a_crash_the_dictation_goes_on_and_the_speaker_sends_again_from_the_noted_part() {
    let before = fixture();
    let speaker = open(&before);
    let id = speaker.dictation().clone();
    say(&speaker, 0).unwrap();
    speaker
        .send(ClientMessage {
            ask: 9,
            command: frame(1),
        })
        .unwrap();
    let received = last_seq(&speaker.pull_all());
    assert_eq!(received, 2);
    std::mem::forget(speaker);
    let after = restart(&before);
    assert_eq!(after.recovery.rebuilt, vec![id.clone()]);
    let speaker = attach(&after, &id, Role::Speaker, received).unwrap();
    let messages = speaker.pull_all();
    let rebuilt = messages.iter().any(|message| match message {
        ServerMessage::Event(event) => matches!(event.kind, EventKind::Rebuilt { .. }),
        _ => false,
    });
    assert!(rebuilt);
    let again = Note::SendAgainFrom {
        part: PartNo(1),
        offset: Samples(0),
    };
    assert_eq!(messages.last(), Some(&ServerMessage::Note(again)));
    assert_eq!(say(&speaker, 1), Ok((Answer::Taken, Answer::Taken)));
    let phrase = speaker.pull_all().into_iter().any(|message| {
        matches!(message, ServerMessage::Event(event) if matches!(event.kind, EventKind::Phrase(_)))
    });
    assert!(phrase);
    let next = attach(&after, &id, Role::Viewer, 0).unwrap();
    assert!(
        next.pull_all()
            .iter()
            .all(|message| !matches!(message, ServerMessage::Note(_)))
    );
}

// covers: REQ-SERVER-010
#[test]
fn a_dictation_with_no_client_expires_and_its_journal_is_deleted() {
    let fixture = fixture();
    let speaker = open(&fixture);
    let id = speaker.dictation().clone();
    say(&speaker, 0).unwrap();
    let viewer = attach(&fixture, &id, Role::Viewer, 0).unwrap();
    drop(speaker);
    fixture.clock.advance(DurationMs(RESUME_SECONDS * 1000));
    fixture.hub.tick();
    assert_eq!(fixture.hub.dictations(), 1, "a client is still there");
    drop(viewer);
    assert_eq!(
        fixture.hub.next_deadline(),
        Some(shruti_core::TimeMs(fixture.now().0 + RESUME_SECONDS * 1000))
    );
    fixture.clock.advance(DurationMs(RESUME_SECONDS * 1000 - 1));
    fixture.hub.tick();
    assert_eq!(fixture.hub.dictations(), 1);
    fixture.clock.advance(DurationMs(1));
    fixture.hub.tick();
    assert_eq!(fixture.hub.dictations(), 0);
    assert_eq!(fixture.journal.bytes_held(), 0);
    assert_eq!(
        attach(&fixture, &id, Role::Viewer, 0).unwrap_err(),
        Refusal::Gone
    );
}

// covers: REQ-SERVER-010
#[test]
fn on_start_expired_and_damaged_journals_are_deleted_before_anything_is_rebuilt() {
    let before = fixture();
    let old = open(&before);
    let old_id = old.dictation().clone();
    std::mem::forget(old);
    before.clock.advance(DurationMs(RESUME_SECONDS * 1000 - 10));
    let recent = open(&before);
    let recent_id = recent.dictation().clone();
    std::mem::forget(recent);
    let mut journal = before.journal.clone();
    let damaged = DictationId::parse("damaged").unwrap();
    journal.append(&damaged, &[1, 2, 3]).unwrap();
    before.clock.advance(DurationMs(10));
    let after = restart(&before);
    assert_eq!(after.recovery.expired, vec![old_id.clone()]);
    assert_eq!(after.recovery.rebuilt, vec![recent_id.clone()]);
    let broken = vec![(
        damaged.clone(),
        RecoveryFault::Journal(JournalError::Damaged),
    )];
    assert_eq!(after.recovery.broken, broken);
    let mut journal = after.journal.clone();
    assert_eq!(journal.dictations().unwrap(), vec![recent_id]);
    assert_eq!(
        attach(&after, &old_id, Role::Viewer, 0).unwrap_err(),
        Refusal::Gone
    );
}

/// A journal that fails while `failing` is set.
struct Failing {
    inner: MemoryJournal,
    failing: Arc<AtomicBool>,
}

impl Journal for Failing {
    fn append(&mut self, dictation: &DictationId, record: &[u8]) -> Result<(), JournalError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(JournalError::Io(std::io::ErrorKind::StorageFull));
        }
        self.inner.append(dictation, record)
    }
    fn records(&mut self, dictation: &DictationId) -> Result<Vec<Vec<u8>>, JournalError> {
        self.inner.records(dictation)
    }
    fn delete(&mut self, dictation: &DictationId) -> Result<(), JournalError> {
        self.inner.delete(dictation)
    }
    fn dictations(&mut self) -> Result<Vec<DictationId>, JournalError> {
        self.inner.dictations()
    }
}

// covers: REQ-SERVER-008
#[test]
fn events_are_journalled_before_any_client_sees_them() {
    let memory = MemoryJournal::new();
    let failing = Arc::new(AtomicBool::new(false));
    let journal = Box::new(Failing {
        inner: memory.clone(),
        failing: Arc::clone(&failing),
    });
    let clock = shruti_hear::FakeClock::at(shruti_core::TimeMs(1_000));
    let fixture = Fixture::with_journal(hub_settings(), journal, clock, memory.clone()).unwrap();
    allow_all(&fixture);
    let speaker = open(&fixture);
    let viewer = attach(&fixture, speaker.dictation(), Role::Viewer, 0).unwrap();
    assert_eq!(
        speaker.send(ClientMessage {
            ask: 1,
            command: frame(0)
        }),
        Ok(Answer::Taken)
    );
    let held = memory.bytes_held();
    failing.store(true, Ordering::SeqCst);
    let cut = speaker.send(ClientMessage {
        ask: 2,
        command: cut(0),
    });
    assert_eq!(cut, Err(SendError::Closed(CloseReason::JournalFailed)));
    for session in [&speaker, &viewer] {
        let messages = session.pull_all();
        assert_eq!(
            last_seq(&messages),
            1,
            "no event of the failed step is shown"
        );
        assert_eq!(
            messages.last(),
            Some(&ServerMessage::Closed(CloseReason::JournalFailed))
        );
    }
    assert_eq!(memory.bytes_held(), held);
    fixture.hub.tick();
    assert_eq!(fixture.hub.dictations(), 0);
    assert_eq!(memory.bytes_held(), 0);
}

// covers: REQ-SERVER-016
#[test]
fn the_hub_in_process_keeps_the_transport_contract() {
    assert_eq!(check(&mut InProcess::default()), Ok(()));
}

#[cfg(feature = "file-journal")]
mod file {
    use super::*;
    use shruti_server::FileJournal;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("shruti-server-{name}-{}", std::process::id()));
        if folder.exists() {
            std::fs::remove_dir_all(&folder).unwrap();
        }
        folder
    }

    // covers: REQ-SERVER-015, REQ-SERVER-009
    #[test]
    fn a_file_journal_survives_a_crash_and_is_deleted_on_expiry() {
        let folder = folder("crash");
        let clock = shruti_hear::FakeClock::at(shruti_core::TimeMs(1_000));
        let start = |clock: &shruti_hear::FakeClock| {
            let journal = Box::new(FileJournal::open(&folder).unwrap());
            let fixture =
                Fixture::with_journal(hub_settings(), journal, clock.clone(), MemoryJournal::new())
                    .unwrap();
            allow_all(&fixture);
            fixture
        };
        let before = start(&clock);
        let speaker = open(&before);
        let id = speaker.dictation().clone();
        say(&speaker, 0).unwrap();
        std::mem::forget(speaker);
        drop(before);
        let after = start(&clock);
        assert_eq!(after.recovery.rebuilt, vec![id.clone()]);
        let speaker = attach(&after, &id, Role::Speaker, 2).unwrap();
        assert_eq!(say(&speaker, 1), Ok((Answer::Taken, Answer::Taken)));
        drop(speaker);
        clock.advance(DurationMs(RESUME_SECONDS * 1000));
        after.hub.tick();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    // covers: REQ-SERVER-022
    #[test]
    fn a_record_torn_by_a_crash_is_cut_off_and_later_records_survive_the_next_crash() {
        use std::io::Write as _;
        let folder = folder("torn");
        let clock = shruti_hear::FakeClock::at(shruti_core::TimeMs(1_000));
        let start = |clock: &shruti_hear::FakeClock| {
            let journal = Box::new(FileJournal::open(&folder).unwrap());
            let fixture =
                Fixture::with_journal(hub_settings(), journal, clock.clone(), MemoryJournal::new())
                    .unwrap();
            allow_all(&fixture);
            fixture
        };
        let first = start(&clock);
        let speaker = open(&first);
        let id = speaker.dictation().clone();
        say(&speaker, 0).unwrap();
        let had = last_seq(&speaker.pull_all());
        std::mem::forget(speaker);
        drop(first);
        // The crash cut the next record short: its length and part of its checksum.
        let file = folder.join(format!("{}.journal", id.as_str()));
        let mut torn = std::fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap();
        torn.write_all(&[200, 0, 0, 0, 1, 2, 3]).unwrap();
        drop(torn);
        let second = start(&clock);
        assert_eq!(second.recovery.rebuilt, vec![id.clone()]);
        let speaker = attach(&second, &id, Role::Speaker, had).unwrap();
        assert_eq!(say(&speaker, 1), Ok((Answer::Taken, Answer::Taken)));
        let latest = last_seq(&speaker.pull_all());
        assert!(latest > had);
        std::mem::forget(speaker);
        drop(second);
        let third = start(&clock);
        assert_eq!(third.recovery.rebuilt, vec![id.clone()], "nothing deleted");
        assert!(third.recovery.broken.is_empty());
        let viewer = attach(&third, &id, Role::Viewer, 0).unwrap();
        let messages = viewer.pull_all();
        let snapshot_latest = messages.iter().find_map(|message| match message {
            ServerMessage::Snapshot { latest, .. } => Some(latest.0),
            _ => None,
        });
        assert!(
            last_seq(&messages).max(snapshot_latest.unwrap_or(0)) >= latest,
            "nothing lost"
        );
        drop(viewer);
        drop(third);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
