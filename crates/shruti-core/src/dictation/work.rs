//! The work in hand: what a crash loses and the client sends again. Sound, hearings under way,
//! results waiting for their turn, and the wishes the core awaits.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::clip::Clip;
use crate::base::units::{PartNo, Revision, SampleOffset, Samples, TimeMs, WishId};
use crate::model::phrase::{Gap, NotHeard, Phrase};
use crate::model::words::Source;
use crate::recognition::compare::Dispute;
use crate::recognition::hearing::Hearing;
use crate::recognition::live::LiveReading;
use crate::sound::store::SoundStore;

/// A part being heard.
#[derive(Clone, Debug)]
pub struct PartHearing {
    /// The hearing.
    pub hearing: Hearing,
    /// The sound, kept until the hearing ends.
    pub clip: Clip,
    /// The part's first sample.
    pub start: SampleOffset,
    /// Its length.
    pub length: Samples,
    /// Sound that never arrived.
    pub gaps: Vec<Gap>,
    /// The code of the language it is heard in.
    pub language: String,
    /// It was heard again in another language, by the script of a refused answer; once only.
    pub switched: bool,
    /// The host heard a voice in it (or did not say): empty text from a recogniser then means
    /// "not understood", not silence.
    pub voiced: bool,
}

/// How a part ended, waiting for its turn to be committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Heard, with the questions its two hearings raise.
    Heard(Box<Phrase>, Vec<Dispute>),
    /// Not heard.
    NotHeard(NotHeard),
    /// Discarded by the client.
    Discarded,
}

/// Live words being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveAsk {
    /// The wish.
    pub wish: WishId,
    /// The part.
    pub part: PartNo,
    /// When it is given up on.
    pub until: TimeMs,
}

/// A placement being prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceAsk {
    /// The wish.
    pub wish: WishId,
    /// The person's revision it was asked on.
    pub owner_revision: Revision,
    /// When it is given up on.
    pub until: TimeMs,
    /// The sources it knows.
    pub known: BTreeSet<Source>,
}

/// Parts held for a speaker that was replaced before it sent them (`Command::Reserve`): from a
/// first part (the key) to `last`, with sound up to `end`, until `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserved {
    /// The last part held.
    pub last: PartNo,
    /// The sample after the held sound.
    pub end: SampleOffset,
    /// When the hold ends: the parts not come then are missing.
    pub until: TimeMs,
}

/// The work in hand of one dictation.
#[derive(Clone, Debug)]
pub struct Work {
    /// Sound not yet heard.
    pub sound: SoundStore,
    /// Parts being heard.
    pub hearings: BTreeMap<PartNo, PartHearing>,
    /// Parts done, waiting for their turn.
    pub done: BTreeMap<PartNo, Resolution>,
    /// Live words being read.
    pub live: Option<LiveAsk>,
    /// Live readings per open part, and the sound each was read up to.
    pub readings: BTreeMap<PartNo, (LiveReading, Samples)>,
    /// A placement being prepared.
    pub place: Option<PlaceAsk>,
    /// Something changed that the next placement should see.
    pub place_needed: bool,
    /// The last placement failed, timed out or was refused.
    pub last_place_failed: bool,
    /// The one more placement a stopping dictation asks for after a failed one was asked.
    pub place_retried: bool,
    /// Why the last placement was refused, for the wish that asks again.
    pub place_refused: Option<crate::model::outcome::PlacementFault>,
    /// A placement was asked for again after a refusal; until one is taken, not again.
    pub refusal_retried: bool,
    /// The counter of wishes in this epoch.
    pub wishes_made: u64,
    /// The highest part seen.
    pub highest_seen: Option<PartNo>,
    /// The part waited for as missing, since when.
    pub missing_since: Option<(PartNo, TimeMs)>,
    /// The latest moment a command brought.
    pub now: TimeMs,
    /// Parts held for a replaced speaker, by their first part.
    pub reserved: BTreeMap<PartNo, Reserved>,
}

impl Work {
    /// Fresh work with the sound store's room reserved.
    #[must_use]
    pub fn new(sound: SoundStore) -> Work {
        Work {
            sound,
            hearings: BTreeMap::new(),
            done: BTreeMap::new(),
            live: None,
            readings: BTreeMap::new(),
            place: None,
            place_needed: false,
            last_place_failed: false,
            place_retried: false,
            place_refused: None,
            refusal_retried: false,
            wishes_made: 0,
            highest_seen: None,
            missing_since: None,
            now: TimeMs(0),
            reserved: BTreeMap::new(),
        }
    }

    /// True when the part is being heard or waits for its turn.
    #[must_use]
    pub fn is_in_hand(&self, part: PartNo) -> bool {
        self.hearings.contains_key(&part) || self.done.contains_key(&part)
    }

    /// True when the part is held for a replaced speaker and the hold has not ended.
    #[must_use]
    pub fn is_reserved(&self, part: PartNo) -> bool {
        self.reserved
            .range(..=part)
            .any(|(_, held)| part <= held.last && !held.until.has_come(self.now))
    }

    /// Records that a part was seen.
    pub fn saw(&mut self, part: PartNo) {
        self.highest_seen = Some(self.highest_seen.map_or(part, |highest| highest.max(part)));
    }
}
