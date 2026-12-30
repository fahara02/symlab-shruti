//! Wishes: what the core needs done outside. It never waits for one: each has an id and a moment
//! after which the core goes on without it. Answers come back as `Command::Result`.

use std::sync::Arc;

use crate::base::clip::Clip;
use crate::base::units::{PartNo, RecogniserNo, Revision, SampleRate, TimeMs, WishId};
use crate::model::outcome::PlacementFault;

/// Hear a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HearWish {
    /// The wish.
    pub id: WishId,
    /// The part.
    pub part: PartNo,
    /// Who should hear it.
    pub recogniser: RecogniserNo,
    /// The language's code.
    pub language: String,
    /// The language's word list, and only that language's; empty for a part the client heard
    /// no voice in (`voiced` false).
    pub words: Arc<[String]>,
    /// The sound.
    pub sound: Clip,
    /// Its sample rate.
    pub sample_rate: SampleRate,
    /// After this moment the answer is no longer waited for.
    pub until: TimeMs,
    /// The same for the same part, recogniser, language and sound, also after a rebuild: a host
    /// joins it with its own id of the dictation and sends it to a provider that takes a key for
    /// repeated requests, so a request made again after a crash is not billed twice.
    pub request_key: u64,
    /// Another recogniser's answer for this part is already in hand or awaited: this is the
    /// second hearing, made to check the first.
    pub second: bool,
    /// The client heard a voice in the part, or did not say (its cut's `voiced`). When false
    /// the part is heard with no word list, and a host may answer it with empty text without
    /// asking anyone (it then ends as silence, `NotHeardReason::Unvoiced`).
    pub voiced: bool,
}

/// Read the live words of an open part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveWish {
    /// The wish.
    pub id: WishId,
    /// The part.
    pub part: PartNo,
    /// The language's code.
    pub language: String,
    /// The sound so far.
    pub sound: Clip,
    /// Its sample rate.
    pub sample_rate: SampleRate,
    /// After this moment the answer is no longer waited for.
    pub until: TimeMs,
}

/// Place the whole dictation again. The placer reads the dictation's phrases, items, questions
/// and focus from the `Dictation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceWish {
    /// The wish.
    pub id: WishId,
    /// The person's revision it is prepared on; a placement for an older one is refused.
    pub owner_revision: Revision,
    /// After this moment the answer is no longer waited for.
    pub until: TimeMs,
    /// Why the last placement was refused, when this wish asks again after a refusal.
    pub refused: Option<PlacementFault>,
}

/// Something the core needs done outside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Hear a part.
    Hear(HearWish),
    /// Read live words.
    ReadLive(LiveWish),
    /// Place the dictation.
    Place(PlaceWish),
    /// The core no longer waits for this wish; its work may stop.
    Forget(WishId),
}
