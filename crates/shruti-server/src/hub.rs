//! The hub: runs dictations for clients that attach with roles. It opens a dictation from one of
//! the host's profiles with the recognisers the host chooses, gives it an id nobody can guess,
//! holds the limits over all dictations, ticks their deadlines, ends a dictation that had no
//! client for `resume_seconds` (and deletes its journal), and on start rebuilds every dictation
//! its journal still holds. Everything outside is injected through [`HubParts`].
//!
//! Locks: the registry of dictations may be held while a dictation's own lock is taken, never
//! the other way round; the journal's lock is taken last and alone. The registry is never held
//! while a journal is written (a dictation starts outside it), and the ticker never waits for a
//! dictation that is busy hearing: it skips it, and the next round catches it up.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use shruti_core::{Seq, Settings, TimeMs};
use shruti_hear::{Driver, World};

use crate::clock::{DriverClock, SharedClock, WallClock};
use crate::id::{DictationId, IdSource};
use crate::journal::details::Details;
use crate::journal::{Beside, Journal, MemoryJournal};
use crate::message::{CloseReason, Hello, JoinOptions, Refusal};
use crate::observe::{Observe, Unobserved};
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

    /// The world for this dictation, when it opens or is rebuilt: a host whose recognisers send
    /// the dictation's id (an HTTP recogniser's `Idempotency-Key`) gives it to them here. The
    /// default is [`Worlds::make`].
    fn make_for(&self, dictation: &DictationId, settings: &Settings) -> World {
        let _same_for_every_dictation = dictation;
        self.make(settings)
    }

    /// The world for this dictation with its owner, the name its limits count against, when the
    /// hub knows it (`None` for a dictation rebuilt after a restart from a journal an older hub
    /// wrote, which kept no details beside it). A host
    /// that keeps budgets per owner reads it here. The default is [`Worlds::make_for`].
    fn make_owned(
        &self,
        dictation: &DictationId,
        owner: Option<&str>,
        settings: &Settings,
    ) -> World {
        let _no_budgets_per_owner = owner;
        self.make_for(dictation, settings)
    }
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
    /// Who watches, for monitoring.
    pub observe: Arc<dyn Observe>,
}

impl HubParts {
    /// Parts with a journal in memory, the wall clock, no watcher and [`DenyAll`]: nobody may
    /// attach until the host sets `authorise`, and nothing is written to disk unless the host
    /// chooses a file journal.
    #[must_use]
    pub fn new(settings: HubSettings, worlds: Box<dyn Worlds>, ids: Box<dyn IdSource>) -> Self {
        HubParts {
            settings,
            worlds,
            ids,
            journal: Box::new(MemoryJournal::new()),
            clock: Arc::new(WallClock::new()),
            authorise: Arc::new(DenyAll),
            observe: Arc::new(Unobserved),
        }
    }
}

/// A dictation in the registry, and the sound room it reserved.
pub(crate) struct Entry {
    /// The dictation.
    pub(crate) room: Arc<Mutex<Room>>,
    /// Its `kept_sound_ms_max`.
    pub(crate) sound_ms: u64,
    /// The principal that opened it; `None` for one rebuilt from a journal with no details
    /// kept beside it.
    pub(crate) owner: Option<String>,
    /// What the host reads of it without its lock (its events after the host's ack).
    pub(crate) view: crate::room::SharedView,
}

/// What every session and the hub share. Recognisers, placer and clock are `Send`, so the hub
/// can be shared between threads.
pub(crate) struct Shared {
    pub(crate) registry: Mutex<BTreeMap<DictationId, Entry>>,
    pub(crate) journal: Mutex<Box<dyn Journal>>,
    pub(crate) clock: SharedClock,
    pub(crate) authorise: Arc<dyn Authorise>,
    pub(crate) observe: Arc<dyn Observe>,
    pub(crate) worlds: Box<dyn Worlds>,
    pub(crate) ids: Mutex<Box<dyn IdSource>>,
    pub(crate) settings: HubSettings,
    /// Live sessions of each principal.
    pub(crate) sessions_by_principal: Mutex<BTreeMap<String, u64>>,
    /// Dictations that went before the host acked them, for [`Hub::take_lost`].
    pub(crate) lost: Mutex<Vec<crate::commits::Lost>>,
    /// While the hub drains: how long clients wait before they come again, in ms.
    pub(crate) draining: Mutex<Option<u64>>,
    /// News of committed events, for the host's waiting pulls.
    pub(crate) news: crate::news::News,
}

/// One session counted against its principal's `sessions_per_principal_max`; dropping it gives
/// the slot back.
pub(crate) struct SessionSlot {
    /// The hub.
    pub(crate) shared: Arc<Shared>,
    principal: String,
}

impl SessionSlot {
    /// Takes a slot for the principal, or refuses when it has all its sessions already.
    fn take(shared: &Arc<Shared>, principal: &str) -> Result<SessionSlot, Refusal> {
        let mut counts = lock(&shared.sessions_by_principal);
        let count = counts.entry(principal.to_owned()).or_insert(0);
        if *count >= shared.settings.sessions_per_principal_max {
            return Err(Refusal::OverLimit {
                limit: "sessions_per_principal_max",
            });
        }
        *count = count.saturating_add(1);
        Ok(SessionSlot {
            shared: Arc::clone(shared),
            principal: principal.to_owned(),
        })
    }
}

impl Drop for SessionSlot {
    fn drop(&mut self) {
        let mut counts = lock(&self.shared.sessions_by_principal);
        let left = counts
            .get(&self.principal)
            .map_or(0, |count| count.saturating_sub(1));
        if left == 0 {
            let _gone = counts.remove(&self.principal);
        } else {
            let _old = counts.insert(self.principal.clone(), left);
        }
    }
}

/// How soon a dictation that was busy when the ticker looked is looked at again, in ms.
pub const BUSY_RETRY_MS: u64 = 50;

/// How many new ids are tried before opening is refused: a collision of random ids is not
/// expected even once.
const ID_TRIES_MAX: u32 = 4;

/// The hub. Clones share it.
#[derive(Clone)]
pub struct Hub {
    pub(crate) shared: Arc<Shared>,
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
            observe: parts.observe,
            worlds: parts.worlds,
            ids: Mutex::new(parts.ids),
            settings: parts.settings,
            sessions_by_principal: Mutex::new(BTreeMap::new()),
            lost: Mutex::new(Vec::new()),
            draining: Mutex::new(None),
            news: crate::news::News::default(),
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
        self.connect_with(caller, hello, &JoinOptions::default())
    }

    /// Begins a session as the hello asks, with what else it says: whether it asks to take over
    /// the speaker, and the lease of the speaker it resumes (see [`crate::Takeover`]).
    ///
    /// # Errors
    ///
    /// Why no session was begun; nothing changed.
    pub fn connect_with(
        &self,
        caller: &Caller,
        hello: &Hello,
        options: &JoinOptions,
    ) -> Result<Session, Refusal> {
        match hello {
            Hello::Open { profile, role } => {
                self.open_joining(caller, profile, (*role, options.hands_over))
            }
            Hello::Attach {
                dictation,
                role,
                received,
            } => {
                let joining = Joining {
                    caller,
                    role: *role,
                    received: *received,
                    take_over: options.take_over,
                    lease: options.lease.as_deref(),
                    hands_over: options.hands_over,
                };
                self.attach(dictation, joining)
            }
        }
    }

    /// Opens a dictation from a profile and attaches the caller with a role.
    ///
    /// # Errors
    ///
    /// Not allowed, an unknown profile, a limit reached, no id, a journal that failed, or a hub
    /// that drains.
    pub fn open(&self, caller: &Caller, profile: &str, role: Role) -> Result<Session, Refusal> {
        self.open_joining(caller, profile, (role, false))
    }

    /// Whether the caller may open a dictation of the profile in the role: it may act for whom it
    /// names, and the host's authorise hook allows the open.
    fn may_open(&self, caller: &Caller, profile: &str, role: Role) -> bool {
        self.may_delegate(caller)
            && self
                .shared
                .authorise
                .allows(caller, &Ask::Open { profile, role })
    }

    /// Opens a dictation and attaches the caller with a role, saying whether it hands over.
    fn open_joining(
        &self,
        caller: &Caller,
        profile: &str,
        (role, hands_over): (Role, bool),
    ) -> Result<Session, Refusal> {
        self.refuse_while_draining()?;
        if !self.may_open(caller, profile, role) {
            return Err(Refusal::NotAllowed);
        }
        let shared = &self.shared;
        let found = shared.settings.profiles.get(profile);
        let settings = found.ok_or(Refusal::UnknownProfile)?.settings().clone();
        let sound_ms = settings.limits().kept_sound_ms_max;
        let accountable = caller.accountable();
        let slot = SessionSlot::take(shared, &accountable)?;
        let id = {
            let registry = lock(&shared.registry);
            check_totals(&registry, sound_ms, &shared.settings, &accountable)?;
            self.new_id(&registry)?
        };
        let joining = Joining {
            caller,
            role,
            received: Seq(0),
            take_over: false,
            lease: None,
            hands_over,
        };
        let details = Details::opened(&accountable, profile, BTreeMap::new());
        shared.keep_details(&id, &details)?;
        // Started outside the registry: its first records are synced to the journal.
        let (mut room, attached) = self.start_room(&id, settings, (joining, &accountable))?;
        room.set_details(details);
        let view = room.view();
        let room = Arc::new(Mutex::new(room));
        let entry = Entry {
            room: Arc::clone(&room),
            sound_ms,
            owner: Some(accountable),
            view,
        };
        self.register(&id, entry)?;
        Ok(Session::new(slot, room, attached, (caller, role, id)))
    }

    /// Puts a started dictation into the registry, checking the totals again (another may have
    /// opened meanwhile); a refusal ends it and deletes its journal.
    pub(crate) fn register(&self, id: &DictationId, entry: Entry) -> Result<(), Refusal> {
        let shared = &self.shared;
        let mut registry = lock(&shared.registry);
        let owner = entry.owner.as_deref().unwrap_or_default();
        let fits =
            check_totals(&registry, entry.sound_ms, &shared.settings, owner).and_then(|()| {
                if registry.contains_key(id) {
                    Err(Refusal::NoId)
                } else {
                    Ok(())
                }
            });
        if let Err(refusal) = fits {
            drop(registry);
            room::lock(&entry.room).end(CloseReason::Left);
            shared.forget_journal(id);
            return Err(refusal);
        }
        let _none = registry.insert(id.clone(), entry);
        Ok(())
    }

    /// Starts a dictation and attaches its first client; a failure deletes what was journalled.
    fn start_room(
        &self,
        id: &DictationId,
        settings: Settings,
        (joining, owner): (Joining<'_>, &str),
    ) -> Result<(Room, Attached), Refusal> {
        let shared = &self.shared;
        let context = shared.context(shared.clock.now());
        let world = shared.world_for(id, Some(owner), &settings);
        let (driver, first) = Driver::start(settings, world);
        let started = Room::new(id.clone(), driver, first, &context).and_then(|mut room| {
            let attached = room.attach(joining, &context)?;
            Ok((room, attached))
        });
        started.inspect_err(|_refused| shared.forget_journal(id))
    }

    /// Attaches the caller to a dictation with a role, after the events it has.
    fn attach(&self, dictation: &DictationId, joining: Joining<'_>) -> Result<Session, Refusal> {
        self.refuse_while_draining()?;
        let shared = &self.shared;
        let role = joining.role;
        if !self.may_delegate(joining.caller)
            || !shared
                .authorise
                .allows(joining.caller, &Ask::Attach { dictation, role })
        {
            return Err(Refusal::NotAllowed);
        }
        let slot = SessionSlot::take(shared, &joining.caller.accountable())?;
        let room = lock(&shared.registry)
            .get(dictation)
            .map(|entry| Arc::clone(&entry.room))
            .ok_or(Refusal::Gone)?;
        let context = shared.context(shared.clock.now());
        let attached = room::lock(&room).attach(joining, &context)?;
        let parts = (joining.caller, role, dictation.clone());
        Ok(Session::new(slot, room, attached, parts))
    }

    /// Sends due ticks to every dictation, and ends those that had no client for too long or
    /// whose journal failed; their journals are deleted. A dictation busy now (a recogniser
    /// hears one of its parts) is skipped, so it never holds up the others: the next tick
    /// catches it up.
    pub fn tick(&self) {
        let shared = &self.shared;
        let now = shared.clock.now();
        let context = shared.context(now);
        let resume_ms = shared.settings.resume_ms();
        let mut gone = Vec::new();
        for (id, entry) in self.rooms() {
            let Some(mut room) = try_lock(&entry) else {
                continue;
            };
            room.tick(&context);
            let expired = room
                .expires_at(resume_ms)
                .is_some_and(|moment| moment.has_come(now));
            if expired && room.ended().is_none() {
                room.end(CloseReason::Expired);
            }
            // An ended dictation waits for the host's acks, within the hold.
            if room.ended().is_some() && room.may_go(now, shared.settings.commit_hold_ms) {
                gone.push(id);
            }
        }
        for id in gone {
            let removed = lock(&shared.registry).remove(&id);
            if let Some(entry) = removed {
                if shared.settings.commit_hold_ms > 0 {
                    self.note_lost(&id, &room::lock(&entry.room), entry.owner.clone());
                }
            }
            shared.forget_journal(&id);
        }
    }

    /// The next moment [`Hub::tick`] has work: a dictation's deadline or an expiry. A dictation
    /// busy now counts as due [`BUSY_RETRY_MS`] from now, so it is looked at again soon without
    /// waiting for it here.
    #[must_use]
    pub fn next_deadline(&self) -> Option<TimeMs> {
        let resume_ms = self.shared.settings.resume_ms();
        let soon = TimeMs(self.shared.clock.now().0.saturating_add(BUSY_RETRY_MS));
        self.rooms()
            .iter()
            .filter_map(|(_id, entry)| {
                let Some(room) = try_lock(entry) else {
                    return Some(soon);
                };
                [room.next_deadline(), room.expires_at(resume_ms)]
                    .into_iter()
                    .flatten()
                    .min()
            })
            .min()
    }

    /// Whether the caller may act for the person it names; true when it names none.
    fn may_delegate(&self, caller: &Caller) -> bool {
        caller.on_behalf_of.as_deref().is_none_or(|person| {
            self.shared.authorise.allows(
                caller,
                &Ask::Delegate {
                    on_behalf_of: person,
                },
            )
        })
    }

    /// Ends every session of this caller in a dictation, matched by either name (a service, or
    /// the person it acts for): the host withdrew the right.
    pub fn revoke(&self, principal: &str, dictation: &DictationId) {
        self.revoke_for(principal, dictation, None);
    }

    /// Ends every session of a caller (by its name, or the person it acts for) on a dictation,
    /// at once, as withdrawn, with the host's own reason in the closing message when given.
    pub fn revoke_for(&self, principal: &str, dictation: &DictationId, detail: Option<&str>) {
        let room = lock(&self.shared.registry)
            .get(dictation)
            .map(|entry| Arc::clone(&entry.room));
        if let Some(room) = room {
            room::lock(&room).revoke_for(principal, detail, self.shared.clock.now());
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
    pub(crate) fn rooms(&self) -> Vec<(DictationId, Arc<Mutex<Room>>)> {
        lock(&self.shared.registry)
            .iter()
            .map(|(id, entry)| (id.clone(), Arc::clone(&entry.room)))
            .collect()
    }

    /// A new id that no dictation here has.
    pub(crate) fn new_id(
        &self,
        registry: &BTreeMap<DictationId, Entry>,
    ) -> Result<DictationId, Refusal> {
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
            observe: &self.observe,
            news: &self.news,
        }
    }

    /// The host's world for a dictation, on the hub's clock.
    pub(crate) fn world_for(
        &self,
        dictation: &DictationId,
        owner: Option<&str>,
        settings: &Settings,
    ) -> World {
        let mut world = self.worlds.make_owned(dictation, owner, settings);
        world.clock = Box::new(DriverClock(Arc::clone(&self.clock)));
        world
    }

    /// Keeps a new dictation's details beside its journal, before its first record, so every
    /// journal this hub writes has them; a failure deletes what was kept.
    pub(crate) fn keep_details(&self, id: &DictationId, details: &Details) -> Result<(), Refusal> {
        let kept = lock(&self.journal).keep_beside(id, Beside::Details, Some(&details.encode()));
        kept.map_err(|_failed| {
            self.forget_journal(id);
            Refusal::JournalFailed
        })
    }

    /// Deletes a dictation's journal. A failure leaves the file for the next start, which deletes
    /// it once it has expired.
    pub(crate) fn forget_journal(&self, id: &DictationId) {
        let mut journal = lock(&self.journal);
        let _kept_for_next_start = journal.delete(id);
    }
}

/// Refuses a dictation over the hub's totals or over its opener's own.
pub(crate) fn check_totals(
    registry: &BTreeMap<DictationId, Entry>,
    sound_ms: u64,
    settings: &HubSettings,
    owner: &str,
) -> Result<(), Refusal> {
    let count = u64::try_from(registry.len()).unwrap_or(u64::MAX);
    if count >= settings.dictations_max {
        return Err(Refusal::OverLimit {
            limit: "dictations_max",
        });
    }
    let owned = registry
        .values()
        .filter(|entry| entry.owner.as_deref() == Some(owner))
        .count();
    if u64::try_from(owned).unwrap_or(u64::MAX) >= settings.dictations_per_principal_max {
        return Err(Refusal::OverLimit {
            limit: "dictations_per_principal_max",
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

/// A dictation's lock if it is free now; `None` while a call holds it. A poisoned lock is taken
/// as it is, as [`room::lock`] does.
pub(crate) fn try_lock(room: &Mutex<Room>) -> Option<MutexGuard<'_, Room>> {
    match room.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Locks shared state. Every change under these locks is one call on a map or a journal, so a
/// panic elsewhere cannot leave it half changed.
pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
