//! The hub: runs dictations for clients that attach with roles. It opens a dictation from one of
//! the host's profiles with the recognisers the host chooses, gives it an id nobody can guess,
//! holds the limits over all dictations, ticks their deadlines, ends a dictation that had no
//! client for `resume_seconds` (and deletes its journal), and on start rebuilds every dictation
//! its journal still holds. Everything outside is injected through [`HubParts`].
//!
//! Locks: the registry of dictations may be held while a dictation's own lock is taken, never
//! the other way round; the journal's lock is taken last and alone.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use shruti_core::{Seq, Settings, TimeMs};
use shruti_hear::{Driver, World};

use crate::clock::{DriverClock, SharedClock, WallClock};
use crate::id::{DictationId, IdSource};
use crate::journal::{Journal, MemoryJournal};
use crate::message::{CloseReason, Hello, Refusal};
use crate::recovery::{Recovery, recover};
use crate::role::{Ask, Authorise, Caller, DenyAll, Role};
use crate::room::{self, Attached, Context, Joining, Room};
use crate::session::Session;
use crate::settings::{Description, HubSettings};

/// Makes the recognisers, live reader and placer of a new dictation: the host's choice.
///
/// # Contract
///
/// Returns quickly and never panics. The hub replaces the world's clock with its own.
pub trait Worlds: Send + Sync {
    /// The world for a dictation with these settings.
    fn make(&self, settings: &Settings) -> World;
}

/// Everything a hub is made of.
pub struct HubParts {
    /// Its settings.
    pub settings: HubSettings,
    /// The recognisers of each dictation.
    pub worlds: Box<dyn Worlds>,
    /// Where ids come from.
    pub ids: Box<dyn IdSource>,
    /// Where events are kept.
    pub journal: Box<dyn Journal>,
    /// The clock of the hub and of every dictation.
    pub clock: SharedClock,
    /// Who may do what.
    pub authorise: Arc<dyn Authorise>,
}

impl HubParts {
    /// Parts with a journal in memory, the wall clock and [`DenyAll`]: nobody may attach until
    /// the host sets `authorise`, and nothing is written to disk unless the host chooses a file
    /// journal.
    #[must_use]
    pub fn new(settings: HubSettings, worlds: Box<dyn Worlds>, ids: Box<dyn IdSource>) -> Self {
        HubParts {
            settings,
            worlds,
            ids,
            journal: Box::new(MemoryJournal::new()),
            clock: Arc::new(WallClock::new()),
            authorise: Arc::new(DenyAll),
        }
    }
}

/// A dictation in the registry, and the sound room it reserved.
pub(crate) struct Entry {
    /// The dictation.
    pub(crate) room: Arc<Mutex<Room>>,
    /// Its `kept_sound_ms_max`.
    pub(crate) sound_ms: u64,
}

/// What every session and the hub share. Recognisers, placer and clock are `Send`, so the hub
/// can be shared between threads.
pub(crate) struct Shared {
    pub(crate) registry: Mutex<BTreeMap<DictationId, Entry>>,
    pub(crate) journal: Mutex<Box<dyn Journal>>,
    pub(crate) clock: SharedClock,
    pub(crate) authorise: Arc<dyn Authorise>,
    pub(crate) worlds: Box<dyn Worlds>,
    pub(crate) ids: Mutex<Box<dyn IdSource>>,
    pub(crate) settings: HubSettings,
}

/// How many new ids are tried before opening is refused: a collision of random ids is not
/// expected even once.
const ID_TRIES_MAX: u32 = 4;

/// The hub. Clones share it.
#[derive(Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

impl Hub {
    /// Starts a hub. Journals of dictations that waited longer than `resume_seconds` are deleted
    /// first; every other dictation in the journal is rebuilt and waits for its clients.
    ///
    /// # Errors
    ///
    /// The names of settings out of range.
    pub fn start(parts: HubParts) -> Result<(Hub, Recovery), Vec<&'static str>> {
        let problems = parts.settings.problems();
        if !problems.is_empty() {
            return Err(problems);
        }
        let shared = Arc::new(Shared {
            registry: Mutex::new(BTreeMap::new()),
            journal: Mutex::new(parts.journal),
            clock: parts.clock,
            authorise: parts.authorise,
            worlds: parts.worlds,
            ids: Mutex::new(parts.ids),
            settings: parts.settings,
        });
        let recovery = recover(&shared);
        Ok((Hub { shared }, recovery))
    }

    /// Begins a session as the client's first message asks.
    ///
    /// # Errors
    ///
    /// Why no session was begun; nothing changed.
    pub fn connect(&self, caller: &Caller, hello: &Hello) -> Result<Session, Refusal> {
        match hello {
            Hello::Open { profile, role } => self.open(caller, profile, *role),
            Hello::Attach {
                dictation,
                role,
                received,
            } => {
                let joining = Joining {
                    caller,
                    role: *role,
                    received: *received,
                };
                self.attach(dictation, joining)
            }
        }
    }

    /// Opens a dictation from a profile and attaches the caller with a role.
    ///
    /// # Errors
    ///
    /// Not allowed, an unknown profile, a limit reached, no id, or a journal that failed.
    pub fn open(&self, caller: &Caller, profile: &str, role: Role) -> Result<Session, Refusal> {
        let shared = &self.shared;
        if !shared
            .authorise
            .allows(caller, &Ask::Open { profile, role })
        {
            return Err(Refusal::NotAllowed);
        }
        let found = shared.settings.profiles.get(profile);
        let settings = found.ok_or(Refusal::UnknownProfile)?.settings().clone();
        let sound_ms = settings.limits().kept_sound_ms_max;
        let mut registry = lock(&shared.registry);
        check_totals(&registry, sound_ms, &shared.settings)?;
        let id = self.new_id(&registry)?;
        let joining = Joining {
            caller,
            role,
            received: Seq(0),
        };
        let (room, attached) = self.start_room(&id, settings, joining)?;
        let room = Arc::new(Mutex::new(room));
        let entry = Entry {
            room: Arc::clone(&room),
            sound_ms,
        };
        let _none = registry.insert(id.clone(), entry);
        Ok(Session::new(
            Arc::clone(shared),
            room,
            attached,
            (caller, role, id),
        ))
    }

    /// Starts a dictation and attaches its first client; a failure deletes what was journalled.
    fn start_room(
        &self,
        id: &DictationId,
        settings: Settings,
        joining: Joining<'_>,
    ) -> Result<(Room, Attached), Refusal> {
        let shared = &self.shared;
        let context = shared.context(shared.clock.now());
        let world = shared.world_for(&settings);
        let (driver, first) = Driver::start(settings, world);
        let started = Room::new(id.clone(), driver, first, &context).and_then(|mut room| {
            let attached = room.attach(joining, &context)?;
            Ok((room, attached))
        });
        started.inspect_err(|_refused| shared.forget_journal(id))
    }

    /// Attaches the caller to a dictation with a role, after the events it has.
    fn attach(&self, dictation: &DictationId, joining: Joining<'_>) -> Result<Session, Refusal> {
        let shared = &self.shared;
        let role = joining.role;
        if !shared
            .authorise
            .allows(joining.caller, &Ask::Attach { dictation, role })
        {
            return Err(Refusal::NotAllowed);
        }
        let room = lock(&shared.registry)
            .get(dictation)
            .map(|entry| Arc::clone(&entry.room))
            .ok_or(Refusal::Gone)?;
        let context = shared.context(shared.clock.now());
        let attached = room::lock(&room).attach(joining, &context)?;
        let parts = (joining.caller, role, dictation.clone());
        Ok(Session::new(Arc::clone(shared), room, attached, parts))
    }

    /// Sends due ticks to every dictation, and ends those that had no client for too long or
    /// whose journal failed; their journals are deleted.
    pub fn tick(&self) {
        let shared = &self.shared;
        let now = shared.clock.now();
        let context = shared.context(now);
        let resume_ms = shared.settings.resume_ms();
        let mut gone = Vec::new();
        for (id, room) in self.rooms() {
            let mut room = room::lock(&room);
            room.tick(&context);
            let expired = room
                .expires_at(resume_ms)
                .is_some_and(|moment| moment.has_come(now));
            if expired && room.ended().is_none() {
                room.end(CloseReason::Expired);
            }
            if room.ended().is_some() {
                gone.push(id);
            }
        }
        let mut registry = lock(&shared.registry);
        for id in gone {
            let _removed = registry.remove(&id);
            shared.forget_journal(&id);
        }
    }

    /// The next moment [`Hub::tick`] has work: a dictation's deadline or an expiry.
    #[must_use]
    pub fn next_deadline(&self) -> Option<TimeMs> {
        let resume_ms = self.shared.settings.resume_ms();
        self.rooms()
            .iter()
            .filter_map(|(_id, room)| {
                let room = room::lock(room);
                [room.next_deadline(), room.expires_at(resume_ms)]
                    .into_iter()
                    .flatten()
                    .min()
            })
            .min()
    }

    /// Ends every session of this caller in a dictation: the host withdrew the right.
    pub fn revoke(&self, principal: &str, dictation: &DictationId) {
        let room = lock(&self.shared.registry)
            .get(dictation)
            .map(|entry| Arc::clone(&entry.room));
        if let Some(room) = room {
            room::lock(&room).revoke(principal, self.shared.clock.now());
        }
    }

    /// What a client needs to know before it opens a dictation.
    #[must_use]
    pub fn describe(&self) -> Description {
        self.shared.settings.describe()
    }

    /// Dictations held now.
    #[must_use]
    pub fn dictations(&self) -> usize {
        lock(&self.shared.registry).len()
    }

    /// Sound room reserved by all dictations, in milliseconds.
    #[must_use]
    pub fn kept_sound_reserved_ms(&self) -> u64 {
        let registry = lock(&self.shared.registry);
        registry
            .values()
            .fold(0, |sum: u64, entry| sum.saturating_add(entry.sound_ms))
    }

    /// Every dictation, so their locks are taken without the registry's.
    fn rooms(&self) -> Vec<(DictationId, Arc<Mutex<Room>>)> {
        lock(&self.shared.registry)
            .iter()
            .map(|(id, entry)| (id.clone(), Arc::clone(&entry.room)))
            .collect()
    }

    /// A new id that no dictation here has.
    fn new_id(&self, registry: &BTreeMap<DictationId, Entry>) -> Result<DictationId, Refusal> {
        let mut ids = lock(&self.shared.ids);
        for _try in 0..ID_TRIES_MAX {
            match ids.next_id() {
                Some(id) if !registry.contains_key(&id) => return Ok(id),
                Some(_taken) => {}
                None => return Err(Refusal::NoId),
            }
        }
        Err(Refusal::NoId)
    }
}

impl Shared {
    /// The context of one call.
    pub(crate) fn context(&self, now: TimeMs) -> Context<'_> {
        Context {
            journal: &self.journal,
            now,
            settings: &self.settings,
        }
    }

    /// The host's world for a dictation, on the hub's clock.
    pub(crate) fn world_for(&self, settings: &Settings) -> World {
        let mut world = self.worlds.make(settings);
        world.clock = Box::new(DriverClock(Arc::clone(&self.clock)));
        world
    }

    /// Deletes a dictation's journal. A failure leaves the file for the next start, which deletes
    /// it once it has expired.
    pub(crate) fn forget_journal(&self, id: &DictationId) {
        let mut journal = lock(&self.journal);
        let _kept_for_next_start = journal.delete(id);
    }
}

/// Refuses a dictation over the hub's totals.
fn check_totals(
    registry: &BTreeMap<DictationId, Entry>,
    sound_ms: u64,
    settings: &HubSettings,
) -> Result<(), Refusal> {
    let count = u64::try_from(registry.len()).unwrap_or(u64::MAX);
    if count >= settings.dictations_max {
        return Err(Refusal::OverLimit {
            limit: "dictations_max",
        });
    }
    let reserved = registry
        .values()
        .fold(0, |sum: u64, entry| sum.saturating_add(entry.sound_ms));
    if reserved.saturating_add(sound_ms) > settings.kept_sound_ms_total_max {
        return Err(Refusal::OverLimit {
            limit: "kept_sound_ms_total_max",
        });
    }
    Ok(())
}

/// Locks shared state. Every change under these locks is one call on a map or a journal, so a
/// panic elsewhere cannot leave it half changed.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
