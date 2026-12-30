//! What a host does without a session (`docs/host-api.md`): open a dictation for a person,
//! list and end dictations, and read the committed events, acking what it stored. With
//! `commit_hold_ms` set, an ended or expired dictation waits for the host's acks, for that long
//! at most; one that goes unacked is reported once through [`Hub::take_lost`].

use std::sync::{Arc, Mutex};

use shruti_core::{Event, Seq};
use shruti_hear::Driver;

use crate::hub::{Entry, Hub, check_totals, lock};
use crate::id::DictationId;
use crate::message::Refusal;
use crate::room::{self, Room};

/// The most events a pull may give.
pub const PULL_EVENTS_MAX: usize = 10_000;
/// The most lost reports kept for the host; past it the oldest go.
const LOST_KEPT_MAX: usize = 10_000;

/// How a dictation stands, for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DictationStatus {
    /// The name its limits count against (`Caller::accountable`); `None` when rebuilt.
    pub owner: Option<String>,
    /// Sessions attached now.
    pub sessions: u64,
    /// Whether one of them is the speaker.
    pub speaker: bool,
    /// Its last event.
    pub latest: Seq,
    /// The last event the host acked.
    pub acked: Seq,
    /// Whether it ended (and waits only for the host's acks).
    pub ended: bool,
}

/// Events of a dictation that went before the host acked them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Lost {
    /// The dictation.
    pub dictation: DictationId,
    /// The name its limits counted against, if known.
    pub owner: Option<String>,
    /// The first unacked event.
    pub from: Seq,
    /// The last.
    pub to: Seq,
    /// Phrases among them.
    pub phrases: u64,
    /// Words in those phrases.
    pub words: u64,
}

impl Hub {
    /// Opens a dictation of a profile for `owner` (the name its limits count against), with no
    /// session: the host has authorised it already. A client then attaches to it.
    ///
    /// # Errors
    ///
    /// An unknown profile, a limit reached, no id, a journal that failed, or a hub that drains.
    pub fn open_unattended(&self, profile: &str, owner: &str) -> Result<DictationId, Refusal> {
        self.refuse_while_draining()?;
        let shared = &self.shared;
        let found = shared.settings.profiles.get(profile);
        let settings = found.ok_or(Refusal::UnknownProfile)?.settings().clone();
        let sound_ms = settings.limits().kept_sound_ms_max;
        let id = {
            let registry = lock(&shared.registry);
            check_totals(&registry, sound_ms, &shared.settings, owner)?;
            self.new_id(&registry)?
        };
        let context = shared.context(shared.clock.now());
        let world = shared.world_for(&id, Some(owner), &settings);
        let (driver, first) = Driver::start(settings, world);
        let room = Room::new(id.clone(), driver, first, &context)
            .inspect_err(|_refused| shared.forget_journal(&id))?;
        let entry = Entry {
            room: Arc::new(Mutex::new(room)),
            sound_ms,
            owner: Some(owner.to_owned()),
        };
        self.register(&id, entry)?;
        Ok(id)
    }

    /// The dictations here, by id.
    #[must_use]
    pub fn dictation_ids(&self) -> Vec<DictationId> {
        lock(&self.shared.registry).keys().cloned().collect()
    }

    /// How a dictation stands; `None` when there is no such dictation.
    #[must_use]
    pub fn status(&self, dictation: &DictationId) -> Option<DictationStatus> {
        let (room, owner) = self.entry(dictation)?;
        let room = room::lock(&room);
        let (sessions, speaker, latest, acked) = room.counts();
        Some(DictationStatus {
            owner,
            sessions,
            speaker,
            latest,
            acked,
            ended: room.ended().is_some(),
        })
    }

    /// Ends a dictation: its sessions are closed as withdrawn, with the host's reason. Its events
    /// stay readable until acked or the hold is over. False when there is no such dictation.
    pub fn end_for(&self, dictation: &DictationId, detail: Option<&str>) -> bool {
        let Some((room, _owner)) = self.entry(dictation) else {
            return false;
        };
        room::lock(&room).end_for(detail);
        true
    }

    /// A dictation's events after the host's ack and after `after`, oldest first, at most `max`
    /// (and at most [`PULL_EVENTS_MAX`]); `None` when there is no such dictation.
    #[must_use]
    pub fn events_after(
        &self,
        dictation: &DictationId,
        after: Seq,
        max: usize,
    ) -> Option<Vec<Event>> {
        let (room, _owner) = self.entry(dictation)?;
        let events = room::lock(&room).events_after(after, max.min(PULL_EVENTS_MAX));
        Some(events)
    }

    /// The host stored a dictation's events up to `seq`. An ack below the last one changes
    /// nothing. False when there is no such dictation.
    pub fn ack(&self, dictation: &DictationId, seq: Seq) -> bool {
        let Some((room, _owner)) = self.entry(dictation) else {
            return false;
        };
        room::lock(&room).ack(seq);
        true
    }

    /// The dictations that went before the host acked all their events, each reported once.
    pub fn take_lost(&self) -> Vec<Lost> {
        std::mem::take(&mut *lock(&self.shared.lost))
    }

    /// A dictation's room and owner.
    fn entry(&self, dictation: &DictationId) -> Option<(Arc<Mutex<Room>>, Option<String>)> {
        let registry = lock(&self.shared.registry);
        let entry = registry.get(dictation)?;
        Some((Arc::clone(&entry.room), entry.owner.clone()))
    }

    /// Notes what a dictation that goes now leaves unacked.
    pub(crate) fn note_lost(&self, dictation: &DictationId, room: &Room, owner: Option<String>) {
        let Some((from, to, phrases, words)) = room.unacked() else {
            return;
        };
        let mut lost = lock(&self.shared.lost);
        if lost.len() >= LOST_KEPT_MAX {
            let _oldest = lost.remove(0);
        }
        lost.push(Lost {
            dictation: dictation.clone(),
            owner,
            from,
            to,
            phrases,
            words,
        });
    }
}
