//! A dictation that is busy (a slow recogniser hears one of its parts, or its journal is slow to
//! sync) holds up nobody else: the ticker skips it and the registry stays free.
#![cfg(feature = "contract")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    missing_docs,
    unused_results
)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use shruti_core::{Settings, TimeMs};
use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
use shruti_hear::{FakeClock, HearFailure, Heard, Recognise, Request, World};
use shruti_server::contract::fixture::{AccessList, HEARD, PROFILE, hub_settings, say};
use shruti_server::{
    Caller, CountingIds, DictationId, Hub, HubParts, Journal, JournalError, MemoryJournal, Role,
    Worlds,
};

/// How long the slow recogniser takes to hear one part.
const SLOW: Duration = Duration::from_millis(1_500);

/// A scripted recogniser that takes [`SLOW`] for every part.
struct SlowRecogniser(ScriptedRecogniser);

impl Recognise for SlowRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        thread::sleep(SLOW);
        self.0.hear(request)
    }
}

struct SlowWorlds;

impl Worlds for SlowWorlds {
    fn make(&self, _settings: &Settings) -> World {
        let recogniser = SlowRecogniser(ScriptedRecogniser::new(vec![Scripted::text(HEARD)]));
        let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
        recognisers.insert("local".to_owned(), Box::new(recogniser));
        World::new(recognisers, Box::new(FakeClock::default()))
    }
}

/// A memory journal whose appends take [`SLOW`] once `slow` is set.
struct SlowJournal {
    inner: MemoryJournal,
    slow: Arc<AtomicBool>,
}

impl Journal for SlowJournal {
    fn append(&mut self, dictation: &DictationId, record: &[u8]) -> Result<(), JournalError> {
        if self.slow.load(Ordering::SeqCst) {
            thread::sleep(SLOW);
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

fn hub(worlds: Box<dyn Worlds>, journal: Box<dyn Journal>) -> (Hub, FakeClock) {
    let access = AccessList::default();
    access.allow("speaker", Role::Speaker);
    access.allow("other", Role::Speaker);
    let clock = FakeClock::at(TimeMs(1_000));
    let mut parts = HubParts::new(hub_settings(), worlds, Box::new(CountingIds::new("d")));
    parts.journal = journal;
    parts.clock = Arc::new(clock.clone());
    parts.authorise = Arc::new(access);
    let (hub, _recovery) = Hub::start(parts).unwrap();
    (hub, clock)
}

// covers: REQ-SERVER-025
#[test]
fn a_dictation_that_hears_slowly_does_not_hold_up_the_ticks_of_the_others() {
    let (hub, _clock) = hub(Box::new(SlowWorlds), Box::new(MemoryJournal::new()));
    let busy = hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    let other = hub
        .open(&Caller::new("other"), PROFILE, Role::Speaker)
        .unwrap();
    let started = Arc::new(Barrier::new(2));
    let hearing = {
        let started = Arc::clone(&started);
        thread::spawn(move || {
            started.wait();
            say(&busy, 0).unwrap();
            busy
        })
    };
    started.wait();
    // Let the cut reach the slow recogniser.
    thread::sleep(Duration::from_millis(300));
    let looked = Instant::now();
    hub.tick();
    let next = hub.next_deadline();
    assert!(
        looked.elapsed() < Duration::from_millis(500),
        "the ticker waited {:?} for a busy dictation",
        looked.elapsed()
    );
    assert!(next.is_some(), "the busy dictation is looked at again soon");
    let opened = Instant::now();
    let third = hub.open(&Caller::new("other"), PROFILE, Role::Speaker);
    assert!(third.is_ok());
    assert!(opened.elapsed() < Duration::from_millis(500));
    drop(other);
    let busy = hearing.join().unwrap();
    drop(busy);
}

// covers: REQ-SERVER-025
#[test]
fn opening_a_dictation_does_not_hold_the_registry_while_its_journal_syncs() {
    let slow = Arc::new(AtomicBool::new(false));
    let journal = SlowJournal {
        inner: MemoryJournal::new(),
        slow: Arc::clone(&slow),
    };
    let (hub, _clock) = hub(Box::new(shruti_server_worlds::Scripted), Box::new(journal));
    slow.store(true, Ordering::SeqCst);
    let opener = {
        let hub = hub.clone();
        thread::spawn(move || {
            hub.open(&Caller::new("speaker"), PROFILE, Role::Speaker)
                .map(|session| session.dictation().clone())
        })
    };
    thread::sleep(Duration::from_millis(300));
    let looked = Instant::now();
    let _held = hub.dictations();
    let _reserved = hub.kept_sound_reserved_ms();
    assert!(
        looked.elapsed() < Duration::from_millis(500),
        "the registry was held {:?} while a journal synced",
        looked.elapsed()
    );
    slow.store(false, Ordering::SeqCst);
    assert!(opener.join().unwrap().is_ok());
    assert_eq!(hub.dictations(), 1);
}

/// Worlds that hear at once.
mod shruti_server_worlds {
    use super::*;

    pub struct Scripted;

    impl Worlds for Scripted {
        fn make(&self, _settings: &Settings) -> World {
            let recogniser =
                ScriptedRecogniser::new(vec![shruti_hear::fakes::Scripted::text(HEARD)]);
            let mut recognisers: BTreeMap<String, Box<dyn Recognise + Send>> = BTreeMap::new();
            recognisers.insert("local".to_owned(), Box::new(recogniser));
            World::new(recognisers, Box::new(FakeClock::default()))
        }
    }
}

/// A channel told each time the hub has news (new events in any dictation).
fn news_of(hub: &Hub) -> std::sync::mpsc::Receiver<()> {
    let (told, news) = std::sync::mpsc::channel::<()>();
    let told = std::sync::Mutex::new(told);
    hub.on_news(Arc::new(move || {
        let _gone = told
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(());
    }));
    news
}

/// Pulls the dictation's events on each piece of news until its first phrase is there; each
/// pull must answer at once. Returns the phrase's seq and the time since `began`.
fn first_phrase_pulled(
    hub: &Hub,
    id: &DictationId,
    news: &std::sync::mpsc::Receiver<()>,
    began: Instant,
) -> (shruti_core::Seq, Duration) {
    loop {
        news.recv_timeout(SLOW * 3)
            .expect("news of the first phrase");
        let looked = Instant::now();
        let events = hub.events_after(id, shruti_core::Seq(0), 1_000).unwrap();
        assert!(
            looked.elapsed() < Duration::from_millis(100),
            "the pull waited {:?} for the dictation",
            looked.elapsed()
        );
        if let Some(event) = events
            .iter()
            .find(|event| matches!(event.kind, shruti_core::EventKind::Phrase(_)))
        {
            return (event.seq, began.elapsed());
        }
    }
}

// covers: REQ-SERVER-042
#[test]
fn the_first_phrase_is_news_at_once_and_its_pull_never_waits_for_the_next_hearing() {
    let (hub, _clock) = hub(Box::new(SlowWorlds), Box::new(MemoryJournal::new()));
    let news = news_of(&hub);
    // The waiting host is told of a dictation opened after it began to wait.
    let before = hub.news_count();
    let speaker = hub
        .open(&Caller::new("speaker"), PROFILE, Role::Speaker)
        .unwrap();
    let id = speaker.dictation().clone();
    assert!(hub.news_count() > before, "its first events are news");
    let speaking = thread::spawn(move || {
        say(&speaker, 0).unwrap();
        // Part 1 follows at once: its hearing holds the dictation for SLOW.
        say(&speaker, 1).unwrap();
        speaker
    });
    let phrase = first_phrase_pulled(&hub, &id, &news, Instant::now());
    assert!(
        phrase.1 < SLOW + Duration::from_millis(500),
        "the first phrase was pulled {:?} after the part was sent",
        phrase.1
    );
    assert_eq!(hub.owner_of(&id).as_deref(), Some("speaker"));
    let speaker = speaking.join().unwrap();
    drop(speaker);
}
