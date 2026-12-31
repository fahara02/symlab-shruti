//! The journal: every dictation's events, written before any client sees them, so that a new hub
//! can rebuild the dictation after a crash. It holds the words heard, which are private text, and
//! never sound. [`MemoryJournal`] keeps them in memory (lost with the process); the file journal
//! (feature `file-journal`) keeps them on the server's own disk and must be chosen by the host.
//!
//! The hub writes one record per call that changed the dictation: the moment it was written and
//! the canonical encoding of the new events ([`Record`]). A journal stores records as bytes.
//! Beside a dictation's journal, never in it, a journal may keep the hub's hold for a replaced
//! speaker (`hold`), the dictation's details and the host's ack ([`Beside`]), so that a hub of
//! any version reads the journal itself as it always did.

pub(crate) mod details;
#[cfg(feature = "file-journal")]
pub mod file;
pub(crate) mod hold;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use shruti_core::{DecodeError, Encoder, Event, TimeMs, decode_events};

use crate::id::DictationId;

/// Where records are kept.
///
/// # Contract
///
/// 1. `append` returns only once the record is as durable as this journal promises; the hub
///    shows the events to clients only after it returns `Ok`.
/// 2. `records` gives every record appended for the dictation, whole and in order.
/// 3. After `delete`, nothing of the dictation can be read back, and it is not listed.
/// 4. It never panics; errors hold no text of a record and no path.
/// 5. A hold kept with `keep_hold` replaces the one before it whole or not at all, `hold` gives
///    it back, and `keep_hold(.., None)` and `delete` remove it.
/// 6. So does each [`Beside`] kept with `keep_beside`: it replaces the one before it of its kind
///    whole or not at all, `beside` gives it back, and `keep_beside(.., None)` and `delete`
///    remove it. `dictations` never lists what is kept beside a journal.
pub trait Journal: Send {
    /// Adds a record at the end of the dictation's journal, creating it if needed.
    ///
    /// # Errors
    ///
    /// When the record could not be kept.
    fn append(&mut self, dictation: &DictationId, record: &[u8]) -> Result<(), JournalError>;

    /// Every record of the dictation, in order; none for an unknown dictation.
    ///
    /// # Errors
    ///
    /// When they could not be read, or are damaged.
    fn records(&mut self, dictation: &DictationId) -> Result<Vec<Vec<u8>>, JournalError>;

    /// Deletes the dictation's journal. Deleting an unknown one is not an error.
    ///
    /// # Errors
    ///
    /// When it could not be deleted.
    fn delete(&mut self, dictation: &DictationId) -> Result<(), JournalError>;

    /// The dictations that have a journal.
    ///
    /// # Errors
    ///
    /// When they could not be listed.
    fn dictations(&mut self) -> Result<Vec<DictationId>, JournalError>;

    /// Cuts off the end of the dictation's journal after its last whole record: the rest of a
    /// record a crash cut short, which was never shown to a client. A new hub calls it for every
    /// dictation before it reads them back, so the next `append` follows a whole record. The
    /// default does nothing: a journal that never keeps part of a record needs nothing more.
    ///
    /// # Errors
    ///
    /// When the journal could not be read or cut.
    fn trim(&mut self, dictation: &DictationId) -> Result<(), JournalError> {
        let _nothing_to_cut = dictation;
        Ok(())
    }

    /// Keeps the hub's hold for a replaced speaker beside the dictation's journal, in place of
    /// the one kept before; `None` removes it. The journal's records never hold it. The default
    /// keeps nothing: a hold is then lost with the process, as before holds were kept.
    ///
    /// # Errors
    ///
    /// When it could not be kept or removed.
    fn keep_hold(
        &mut self,
        dictation: &DictationId,
        hold: Option<&[u8]>,
    ) -> Result<(), JournalError> {
        let _kept_nowhere = (dictation, hold);
        Ok(())
    }

    /// The hold kept beside the dictation's journal, if any.
    ///
    /// # Errors
    ///
    /// When it could not be read.
    fn hold(&mut self, dictation: &DictationId) -> Result<Option<Vec<u8>>, JournalError> {
        let _none_kept = dictation;
        Ok(None)
    }

    /// Keeps what the hub keeps beside the dictation's journal, of one kind, in place of the one
    /// of that kind kept before; `None` removes it. The journal's records never hold it. The
    /// default keeps nothing: the dictation's details and the host's ack are then lost with the
    /// process, as before they were kept.
    ///
    /// # Errors
    ///
    /// When it could not be kept or removed.
    fn keep_beside(
        &mut self,
        dictation: &DictationId,
        kind: Beside,
        bytes: Option<&[u8]>,
    ) -> Result<(), JournalError> {
        let _kept_nowhere = (dictation, kind, bytes);
        Ok(())
    }

    /// What is kept beside the dictation's journal of one kind, if any.
    ///
    /// # Errors
    ///
    /// When it could not be read.
    fn beside(
        &mut self,
        dictation: &DictationId,
        kind: Beside,
    ) -> Result<Option<Vec<u8>>, JournalError> {
        let _none_kept = (dictation, kind);
        Ok(None)
    }

    /// Removes what is kept beside journals that are gone: a hub older than this one deletes a
    /// journal and its hold only. A new hub calls it before it reads its journals back. The
    /// default does nothing.
    ///
    /// # Errors
    ///
    /// When the journals could not be listed or what is left could not be removed.
    fn tidy(&mut self) -> Result<(), JournalError> {
        Ok(())
    }
}

/// What the hub keeps beside a dictation's journal, besides a hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Beside {
    /// The dictation's details: given when it opened (its owner and profile), and the host's
    /// notes since. Kept when it opens and when a note changes.
    Details,
    /// The last event the host acked. Kept when an ack moves it on.
    Acked,
}

impl Beside {
    /// The kinds, in order.
    pub const ALL: [Beside; 2] = [Beside::Details, Beside::Acked];
}

/// What went wrong with a journal. No path and no content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JournalError {
    /// Reading or writing failed.
    Io(std::io::ErrorKind),
    /// A record is damaged or of another version.
    Damaged,
}

/// One record: the moment it was written and the events it adds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// When the hub wrote it, on the hub's clock.
    pub written_at: TimeMs,
    /// The new events.
    pub events: Vec<Event>,
}

/// Bytes of the moment at the start of a record.
const MOMENT_BYTES: usize = 8;

impl Record {
    /// The record's bytes: the moment as 8 bytes, least significant first, then the canonical
    /// encoding of the events (`shruti_core::decode_events` reads it).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Encoder::new();
        out.list(&self.events);
        let mut bytes = self.written_at.0.to_le_bytes().to_vec();
        bytes.extend_from_slice(out.bytes());
        bytes
    }

    /// Reads a record, strictly.
    ///
    /// # Errors
    ///
    /// When the bytes are not exactly one record.
    pub fn decode(bytes: &[u8]) -> Result<Record, DecodeError> {
        let (moment, rest) = bytes
            .split_first_chunk::<MOMENT_BYTES>()
            .ok_or(DecodeError::Truncated)?;
        Ok(Record {
            written_at: TimeMs(u64::from_le_bytes(*moment)),
            events: decode_events(rest)?,
        })
    }
}

/// What a memory journal keeps beside its journals, by dictation and kind.
type KeptBeside = BTreeMap<(DictationId, Beside), Vec<u8>>;

/// Records shared in memory. Clones share the records, so a test can start a second hub on the
/// journal of the first, as after a crash. Everything is lost with the process.
#[derive(Clone, Debug, Default)]
pub struct MemoryJournal {
    dictations: Arc<Mutex<BTreeMap<DictationId, Vec<Vec<u8>>>>>,
    holds: Arc<Mutex<BTreeMap<DictationId, Vec<u8>>>>,
    beside: Arc<Mutex<KeptBeside>>,
}

impl MemoryJournal {
    /// An empty journal.
    #[must_use]
    pub fn new() -> MemoryJournal {
        MemoryJournal::default()
    }

    /// Bytes held in all records and holds, to show that nothing is left behind.
    #[must_use]
    pub fn bytes_held(&self) -> usize {
        let dictations = self
            .dictations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let records: usize = dictations.values().flatten().map(Vec::len).sum();
        let holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        let held: usize = holds.values().map(Vec::len).sum();
        drop(holds);
        let beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        let kept: usize = beside.values().map(Vec::len).sum();
        records.saturating_add(held).saturating_add(kept)
    }
}

impl Journal for MemoryJournal {
    fn append(&mut self, dictation: &DictationId, record: &[u8]) -> Result<(), JournalError> {
        let mut dictations = self
            .dictations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        dictations
            .entry(dictation.clone())
            .or_default()
            .push(record.to_vec());
        Ok(())
    }

    fn records(&mut self, dictation: &DictationId) -> Result<Vec<Vec<u8>>, JournalError> {
        let dictations = self
            .dictations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(dictations.get(dictation).cloned().unwrap_or_default())
    }

    fn delete(&mut self, dictation: &DictationId) -> Result<(), JournalError> {
        let mut dictations = self
            .dictations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _removed = dictations.remove(dictation);
        drop(dictations);
        let mut holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        let _hold = holds.remove(dictation);
        drop(holds);
        let mut beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        beside.retain(|(id, _kind), _bytes| id != dictation);
        Ok(())
    }

    fn dictations(&mut self) -> Result<Vec<DictationId>, JournalError> {
        let dictations = self
            .dictations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(dictations.keys().cloned().collect())
    }

    fn keep_hold(
        &mut self,
        dictation: &DictationId,
        hold: Option<&[u8]>,
    ) -> Result<(), JournalError> {
        let mut holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        let _before = match hold {
            Some(bytes) => holds.insert(dictation.clone(), bytes.to_vec()),
            None => holds.remove(dictation),
        };
        Ok(())
    }

    fn hold(&mut self, dictation: &DictationId) -> Result<Option<Vec<u8>>, JournalError> {
        let holds = self.holds.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(holds.get(dictation).cloned())
    }

    fn keep_beside(
        &mut self,
        dictation: &DictationId,
        kind: Beside,
        bytes: Option<&[u8]>,
    ) -> Result<(), JournalError> {
        let mut beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (dictation.clone(), kind);
        let _before = match bytes {
            Some(bytes) => beside.insert(key, bytes.to_vec()),
            None => beside.remove(&key),
        };
        Ok(())
    }

    fn beside(
        &mut self,
        dictation: &DictationId,
        kind: Beside,
    ) -> Result<Option<Vec<u8>>, JournalError> {
        let beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(beside.get(&(dictation.clone(), kind)).cloned())
    }
}

/// Reads every record of a dictation into its events and the moment of its last write.
///
/// # Errors
///
/// [`JournalError::Damaged`] when a record does not decode or the journal is empty.
pub fn read_back(
    journal: &mut dyn Journal,
    dictation: &DictationId,
) -> Result<(Vec<Event>, TimeMs), JournalError> {
    let mut events = Vec::new();
    let mut last = None;
    for bytes in journal.records(dictation)? {
        let record = Record::decode(&bytes).map_err(|_damaged| JournalError::Damaged)?;
        events.extend(record.events);
        last = Some(record.written_at);
    }
    let last = last.ok_or(JournalError::Damaged)?;
    Ok((events, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVER-008
    #[test]
    fn a_record_reads_back_and_a_damaged_one_does_not() {
        let record = Record {
            written_at: TimeMs(1234),
            events: Vec::new(),
        };
        let bytes = record.encode();
        assert_eq!(Record::decode(&bytes), Ok(record));
        assert!(Record::decode(&bytes[..4]).is_err());
        let mut longer = bytes;
        longer.push(0);
        assert!(Record::decode(&longer).is_err());
    }
}
