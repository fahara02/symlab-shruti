//! Rebuilding after a crash. A new hub reads its journal: first every journal is trimmed after its
//! last whole record (a crash may have cut the last one short), so what is appended next follows
//! a whole record. Then every dictation that waited longer than `resume_seconds` since its last
//! write is deleted, and so is every journal that cannot be read or rebuilt, as its text can no
//! longer serve anyone. Then every other dictation is rebuilt with `Dictation::rebuild` and
//! waits for its clients; its speaker is told where to send sound again from. A hold for a
//! replaced speaker kept beside the journal is held again until the moment it was held until; one
//! that cannot be read is let go, and the journal kept. So are the dictation's details (its owner,
//! profile and the host's notes) and the host's ack kept beside it: read back, the rebuilt
//! dictation keeps its owner (its limits and the host's budgets count it as before), the host
//! sees its details, and its pull goes on after its last ack. What cannot be read is let go and
//! the journal kept: a journal an older hub wrote has none, and is rebuilt as before. Before any
//! of it, what an older hub left beside journals it deleted is removed (`Journal::tidy`).

use std::sync::{Arc, Mutex};

use shruti_core::{Event, EventKind, InternalFault, Seq, TimeMs};
use shruti_hear::Driver;

use crate::hub::{Entry, Shared, lock};
use crate::id::DictationId;
use crate::journal::details::{self, Details};
use crate::journal::hold::Hold;
use crate::journal::{Beside, JournalError, read_back};
use crate::room::Room;

/// What a new hub found in its journal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Recovery {
    /// Dictations rebuilt, waiting for their clients.
    pub rebuilt: Vec<DictationId>,
    /// Dictations that waited too long; their journals are deleted.
    pub expired: Vec<DictationId>,
    /// Dictations whose journal could not be used; their journals are deleted.
    pub broken: Vec<(DictationId, RecoveryFault)>,
    /// The journal could not list its dictations: nothing was rebuilt or deleted.
    pub unlisted: Option<JournalError>,
}

/// Why a journal could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryFault {
    /// It could not be read, or is damaged.
    Journal(JournalError),
    /// It does not begin with the dictation's settings.
    NoSettings,
    /// The core refused to rebuild from it.
    Rebuild(InternalFault),
    /// The hub could not write the rebuild's own events.
    JournalFailed,
}

/// Reads the journal into the registry; see the module's comment.
pub(crate) fn recover(shared: &Shared) -> Recovery {
    let mut recovery = Recovery::default();
    let mut journal = lock(&shared.journal);
    // Best effort: what is left is never read, as no journal is listed for it.
    let _left_for_later = journal.tidy();
    let listed = journal.dictations();
    drop(journal);
    let ids = match listed {
        Ok(ids) => ids,
        Err(error) => {
            recovery.unlisted = Some(error);
            return recovery;
        }
    };
    let now = shared.clock.now();
    let mut kept = Vec::new();
    for id in ids {
        match read(shared, &id, now) {
            Ok(Some(events)) => kept.push((id, events)),
            Ok(None) => drop_journal(shared, id, &mut recovery.expired),
            Err(fault) => drop_broken(shared, id, fault, &mut recovery),
        }
    }
    for (id, events) in kept {
        match rebuild(shared, &id, events, now) {
            Ok(()) => recovery.rebuilt.push(id),
            Err(fault) => drop_broken(shared, id, fault, &mut recovery),
        }
    }
    recovery
}

/// The events of a dictation that has not expired; `None` when it has.
fn read(
    shared: &Shared,
    id: &DictationId,
    now: TimeMs,
) -> Result<Option<Vec<Event>>, RecoveryFault> {
    let mut journal = lock(&shared.journal);
    journal.trim(id).map_err(RecoveryFault::Journal)?;
    let read = read_back(&mut **journal, id);
    drop(journal);
    let (events, last) = read.map_err(RecoveryFault::Journal)?;
    let expired = now.0.saturating_sub(last.0) >= shared.settings.resume_ms();
    Ok((!expired).then_some(events))
}

/// Rebuilds one dictation into the registry.
fn rebuild(
    shared: &Shared,
    id: &DictationId,
    events: Vec<Event>,
    now: TimeMs,
) -> Result<(), RecoveryFault> {
    let settings = match events.first().map(|event| &event.kind) {
        Some(EventKind::Started(settings)) => (**settings).clone(),
        _ => return Err(RecoveryFault::NoSettings),
    };
    let sound_ms = settings.limits().kept_sound_ms_max;
    let (kept_details, acked) = kept_beside(shared, id);
    let owner = kept_details.owner.clone();
    let world = shared.world_for(id, owner.as_deref(), &settings);
    let (driver, first) = Driver::rebuild(events, world).map_err(RecoveryFault::Rebuild)?;
    let context = shared.context(now);
    let mut room = Room::new(id.clone(), driver, first, &context)
        .map_err(|_refused| RecoveryFault::JournalFailed)?;
    room.set_details(kept_details);
    room.ack_again(acked);
    let kept = lock(&shared.journal).hold(id).ok().flatten();
    room.hold_again(kept.and_then(|bytes| Hold::decode(&bytes).ok()), &context);
    let view = room.view();
    let entry = Entry {
        room: Arc::new(Mutex::new(room)),
        sound_ms,
        owner,
        view,
    };
    let _none = lock(&shared.registry).insert(id.clone(), entry);
    Ok(())
}

/// The details and the host's ack kept beside a journal; what is missing or cannot be read is
/// let go: no details, and nothing acked (the host is given every event again, never fewer).
fn kept_beside(shared: &Shared, id: &DictationId) -> (Details, Seq) {
    let mut journal = lock(&shared.journal);
    let found = journal.beside(id, Beside::Details).ok().flatten();
    let acked = journal.beside(id, Beside::Acked).ok().flatten();
    drop(journal);
    let found = found.and_then(|bytes| Details::decode(&bytes).ok());
    let acked = acked.and_then(|bytes| details::decode_acked(&bytes).ok());
    (found.unwrap_or_default(), acked.unwrap_or(Seq(0)))
}

/// Deletes a journal and lists its dictation.
fn drop_journal(shared: &Shared, id: DictationId, list: &mut Vec<DictationId>) {
    shared.forget_journal(&id);
    list.push(id);
}

/// Deletes a journal that could not be used, with its fault.
fn drop_broken(shared: &Shared, id: DictationId, fault: RecoveryFault, recovery: &mut Recovery) {
    shared.forget_journal(&id);
    recovery.broken.push((id, fault));
}
