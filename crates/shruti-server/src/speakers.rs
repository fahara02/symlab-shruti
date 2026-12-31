//! Who spoke the words of a part, as the hub's edge worked it out (with Kantha, from the host's
//! labels, the recognisers' own speaker turns and its sidecar): a `speakers` message for every
//! session, after the part's phrase. It is not an event: not numbered, not journalled, never
//! read by the engine. The hub keeps the last one of each part (bounded) and sends them again
//! to a session that attaches, after its events; after a restart they are gone, as the digests
//! of parts heard before it are.
//!
//! The edge delivers them without waiting: a dictation busy hearing a part is skipped
//! ([`Hub::speakers`] says so) and the edge tries again later, so a commit never waits on
//! speakers, and speakers never wait on another dictation.

use std::sync::{Arc, Weak};

use shruti_core::{PartNo, Permille};

use crate::hub::{Hub, Shared, lock};
use crate::id::DictationId;

/// Words of one speaker in a row: `from_word` to `to_word` (included) of the part's phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct WordTurn {
    /// The first word's index in the phrase.
    pub from_word: u32,
    /// The last word's index, included.
    pub to_word: u32,
    /// The speaker, a number for this dictation from 1, never reused.
    pub speaker: u32,
    /// How sure the evidence was, when it said.
    pub confidence: Option<Permille>,
}

impl WordTurn {
    /// A run of words of one speaker.
    #[must_use]
    pub const fn new(
        (from_word, to_word): (u32, u32),
        speaker: u32,
        confidence: Option<Permille>,
    ) -> WordTurn {
        WordTurn {
            from_word,
            to_word,
            speaker,
            confidence,
        }
    }
}

/// What is known of a speaker: the host's role (its own label) and the enrolled id its voice
/// matched, when either is known. The host maps a speaker to a person through these, never
/// through the hub.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Person {
    /// The speaker's number.
    pub speaker: u32,
    /// The first role a host label gave it.
    pub role: Option<String>,
    /// The first enrolled voice it matched.
    pub enrolled: Option<String>,
}

impl Person {
    /// A speaker with what is known of it.
    #[must_use]
    pub const fn new(speaker: u32, role: Option<String>, enrolled: Option<String>) -> Person {
        Person {
            speaker,
            role,
            enrolled,
        }
    }
}

/// The speakers of one part's phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Speakers {
    /// The part.
    pub part: PartNo,
    /// The speaker of most of the part; `None` when nothing says.
    pub speaker: Option<u32>,
    /// Runs of its words, by first word; a word in no run takes `speaker`. Empty when the
    /// phrase has no word times.
    pub turns: Vec<WordTurn>,
    /// What is known of every speaker of the dictation so far, by number.
    pub people: Vec<Person>,
}

impl Speakers {
    /// The speakers of a part.
    #[must_use]
    pub const fn new(
        part: PartNo,
        speaker: Option<u32>,
        turns: Vec<WordTurn>,
        people: Vec<Person>,
    ) -> Speakers {
        Speakers {
            part,
            speaker,
            turns,
            people,
        }
    }
}

/// Whether a part's speakers reached its dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Delivered {
    /// Kept and queued for every session.
    Sent,
    /// The dictation is busy (a recogniser hears one of its parts): nothing changed; try again.
    Busy,
    /// No such dictation, or it ended: nothing to do.
    Gone,
}

impl Hub {
    /// Gives a part's speakers to its dictation without waiting for it: kept (the last of each
    /// part, bounded) and sent to every session, or [`Delivered::Busy`] while the dictation is
    /// busy, so the caller tries again later.
    #[must_use]
    pub fn speakers(&self, dictation: &DictationId, speakers: Speakers) -> Delivered {
        let room = lock(&self.shared.registry)
            .get(dictation)
            .map(|entry| Arc::clone(&entry.room));
        let Some(room) = room else {
            return Delivered::Gone;
        };
        match room.try_lock() {
            Ok(mut room) => room.speakers(speakers),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                poisoned.into_inner().speakers(speakers)
            }
            Err(std::sync::TryLockError::WouldBlock) => Delivered::Busy,
        }
    }

    /// A handle that does not keep the hub alive, for a helper the hub's own parts hold (its
    /// watcher, say).
    #[must_use]
    pub fn downgrade(&self) -> WeakHub {
        WeakHub(Arc::downgrade(&self.shared))
    }
}

/// A hub held without keeping it alive ([`Hub::downgrade`]).
#[derive(Clone, Debug, Default)]
pub struct WeakHub(Weak<Shared>);

impl WeakHub {
    /// The hub, while it is still there.
    #[must_use]
    pub fn upgrade(&self) -> Option<Hub> {
        self.0.upgrade().map(|shared| Hub { shared })
    }
}
