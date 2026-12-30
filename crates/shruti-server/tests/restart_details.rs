//! A restart on the file journal keeps what the host gave at open and since (the owner, the
//! profile, the notes) and the host's ack, so its pull goes on after the last ack: only unacked
//! events come again. A journal with nothing kept beside it (one an older hub wrote), or with
//! details that do not read, is rebuilt as before, never refused.
#![cfg(all(feature = "contract", feature = "file-journal"))]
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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use shruti_core::{EventKind, Seq};
use shruti_hear::FakeClock;
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings, say};
use shruti_server::{
    Caller, DictationId, FileJournal, Hello, HubSettings, MemoryJournal, Role, Session,
};

/// The owner a host's open for a person of a tenant gives (`tenant`, the host, the person).
const OWNER: &str = "tenant-1\u{1f}host\u{0}person-a";

fn settings() -> HubSettings {
    HubSettings {
        commit_hold_ms: 60_000,
        ..hub_settings()
    }
}

/// A folder of its own under the temporary folder.
fn folder(name: &str) -> PathBuf {
    let unique = format!("shruti-restart-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(unique);
    let _fresh = std::fs::remove_dir_all(&folder);
    folder
}

/// A hub on the file journal in this folder, on this clock: a start, or a restart after a crash.
fn hub_on(folder: &Path, clock: FakeClock) -> Fixture {
    let journal = FileJournal::open(folder).unwrap();
    let fixture =
        Fixture::with_journal(settings(), Box::new(journal), clock, MemoryJournal::new()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture
}

fn speak(fixture: &Fixture, id: &DictationId, received: u64) -> Session {
    let hello = Hello::Attach {
        dictation: id.clone(),
        role: Role::Speaker,
        received: Seq(received),
    };
    fixture
        .hub
        .connect(&Caller::new("speaker"), &hello)
        .unwrap()
}

fn seqs(fixture: &Fixture, id: &DictationId) -> Vec<u64> {
    fixture
        .hub
        .events_after(id, Seq(0), 1_000)
        .unwrap()
        .iter()
        .map(|event| event.seq.0)
        .collect()
}

fn notes() -> BTreeMap<String, String> {
    let mut notes = BTreeMap::new();
    notes.insert("label".to_owned(), "note".to_owned());
    notes
}

// covers: REQ-SERVER-040, REQ-SERVER-041
#[test]
fn a_restart_keeps_the_details_the_notes_and_the_ack() {
    let folder = folder("details");
    let before = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(1_000)));
    let id = before
        .hub
        .open_unattended_noted(PROFILE, OWNER, &notes())
        .unwrap();
    assert!(
        before
            .hub
            .note(&id, "grant:person-a", Some("{\"roles\":[\"speaker\"]}"))
    );
    assert!(before.hub.note(&id, "traceparent", Some("00-trace")));
    assert!(before.hub.note(&id, "traceparent", None), "a note goes");
    let speaker = speak(&before, &id, 0);
    say(&speaker, 0).unwrap();
    let pulled = seqs(&before, &id);
    assert!(pulled.len() >= 2, "{pulled:?}");
    let acked = *pulled.last().unwrap();
    assert!(before.hub.ack(&id, Seq(acked)));
    let shown = before.hub.status(&id).unwrap();
    std::mem::forget(speaker);
    drop(before);

    let after = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(2_000)));
    assert_eq!(after.recovery.rebuilt, vec![id.clone()]);
    let status = after.hub.status(&id).unwrap();
    assert_eq!(status.owner.as_deref(), Some(OWNER));
    assert_eq!(status.profile.as_deref(), Some(PROFILE));
    assert_eq!(status.notes, shown.notes);
    assert_eq!(status.notes.get("label").map(String::as_str), Some("note"));
    assert!(status.notes.contains_key("grant:person-a"));
    assert!(!status.notes.contains_key("traceparent"));
    assert_eq!(status.acked, Seq(acked), "the ack survives the restart");
    // The pull goes on after the last ack: only the rebuild's own event is new.
    let again = seqs(&after, &id);
    assert!(
        again.iter().all(|seq| *seq > acked),
        "acked events never come again: {again:?}"
    );
    let rebuilt = after.hub.events_after(&id, Seq(0), 1_000).unwrap();
    assert!(
        rebuilt
            .iter()
            .any(|event| matches!(event.kind, EventKind::Rebuilt { .. }))
    );
    // The speaker comes back and says part 1: its events come, with the same owner.
    let speaker = speak(&after, &id, acked);
    say(&speaker, 1).unwrap();
    let more = seqs(&after, &id);
    assert!(more.len() > again.len());
    assert!(more.iter().all(|seq| *seq > acked));
    assert_eq!(after.hub.status(&id).unwrap().owner.as_deref(), Some(OWNER));
    // A host at its limit of dictations per owner still counts the rebuilt one.
    drop(speaker);
    let _cleaned = std::fs::remove_dir_all(&folder);
}

// covers: REQ-SERVER-041
#[test]
fn a_crash_between_storing_and_acking_gives_the_unacked_events_again_and_no_acked_one() {
    let folder = folder("unacked");
    let before = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(1_000)));
    let id = before.hub.open_unattended(PROFILE, OWNER).unwrap();
    let speaker = speak(&before, &id, 0);
    say(&speaker, 0).unwrap();
    say(&speaker, 1).unwrap();
    let pulled = seqs(&before, &id);
    assert!(pulled.len() >= 3, "{pulled:?}");
    // The host stored every event it pulled, acked the first, and crashed with the hub before it
    // acked the rest.
    let acked = pulled[0];
    assert!(before.hub.ack(&id, Seq(acked)));
    std::mem::forget(speaker);
    drop(before);

    let after = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(2_000)));
    assert_eq!(after.hub.status(&id).unwrap().acked, Seq(acked));
    let again = seqs(&after, &id);
    let unacked: Vec<u64> = pulled.iter().copied().filter(|seq| *seq > acked).collect();
    assert_eq!(
        again.get(..unacked.len()),
        Some(unacked.as_slice()),
        "every unacked event comes again, in order"
    );
    assert!(again.iter().all(|seq| *seq > acked), "no acked one does");
    let _cleaned = std::fs::remove_dir_all(&folder);
}

// covers: REQ-SERVER-040
#[test]
fn a_journal_with_nothing_beside_it_or_unreadable_details_is_rebuilt_as_before() {
    let folder = folder("older");
    let before = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(1_000)));
    let older = before.hub.open_unattended(PROFILE, OWNER).unwrap();
    let damaged = before.hub.open_unattended(PROFILE, OWNER).unwrap();
    for id in [&older, &damaged] {
        let speaker = speak(&before, id, 0);
        say(&speaker, 0).unwrap();
        assert!(before.hub.ack(id, Seq(1)));
        std::mem::forget(speaker);
    }
    drop(before);
    // As an older hub wrote it: no details and no ack beside the journal.
    for ending in ["meta", "acks"] {
        let path = folder.join(format!("{}.journal.{ending}", older.as_str()));
        std::fs::remove_file(path).unwrap();
    }
    // Details of a newer kind this hub does not read, and an ack cut short.
    let meta = folder.join(format!("{}.journal.meta", damaged.as_str()));
    std::fs::write(&meta, [0_u8, 1, 9, 2]).unwrap();
    let acks = folder.join(format!("{}.journal.acks", damaged.as_str()));
    std::fs::write(&acks, [0_u8]).unwrap();

    let after = hub_on(&folder, FakeClock::at(shruti_core::TimeMs(2_000)));
    let mut rebuilt = after.recovery.rebuilt.clone();
    rebuilt.sort();
    let mut expected = vec![older.clone(), damaged.clone()];
    expected.sort();
    assert_eq!(rebuilt, expected, "never refused");
    assert!(after.recovery.broken.is_empty());
    for id in [&older, &damaged] {
        let status = after.hub.status(id).unwrap();
        assert_eq!((status.owner, status.profile), (None, None));
        assert_eq!(
            status.acked,
            Seq(0),
            "every event is given again, never fewer"
        );
        assert_eq!(seqs(&after, id).first(), Some(&1));
    }
    let _cleaned = std::fs::remove_dir_all(&folder);
}
