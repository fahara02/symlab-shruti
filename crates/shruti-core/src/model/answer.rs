//! Answers to wishes, as the host's recognisers and placer give them. They come from outside, so
//! the core checks every one before it counts.

use crate::base::spoken::Spoken;
use crate::base::units::{ItemId, Permille};
use crate::model::form::ProposedForm;
use crate::model::item::{Certainty, Place};
use crate::model::words::Span;

/// Why a wish could not be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WishFailed {
    /// It went wrong.
    Error,
    /// The other side refused it.
    Refused,
    /// The other side is not there.
    Unavailable,
}

/// An item a placer proposes. It has spans, never text: the core builds the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposedItem {
    /// An item of the engine's to keep under this id; `None` for a new one.
    pub keep: Option<ItemId>,
    /// Where it goes.
    pub place: Place,
    /// How sure the placer is. The core lowers it for words in doubt.
    pub certainty: Certainty,
    /// The heard words, in order.
    pub spans: Vec<Span>,
}

/// A whole placement as proposed: all the engine's items for the words it covers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proposal {
    /// The items.
    pub items: Vec<ProposedItem>,
    /// Rules of the engine to write some of their words another way; the core computes what
    /// they write.
    pub forms: Vec<ProposedForm>,
}

/// When a word was said, in milliseconds from the start of the part's sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordTime {
    /// When the word begins.
    pub start_ms: u32,
    /// When it ends.
    pub end_ms: u32,
}

/// The answer to a wish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WishAnswer {
    /// A recogniser's final text for a part. Empty text, or only spaces, means it heard nothing:
    /// the part ends as silence (or as not understood when the host heard a voice in it), and no
    /// other recogniser is asked about it.
    Heard {
        /// The text.
        text: Spoken,
        /// Its confidence, when the recogniser gives one.
        confidence: Option<Permille>,
        /// The recogniser says its text is provisional: its words are shown to be checked, as a
        /// fallback's are.
        provisional: bool,
    },
    /// A recogniser's final text with the time of every word, so that each placed word can be
    /// traced to the sound it came from. One time per word, in order, inside the part.
    HeardTimed {
        /// The text.
        text: Spoken,
        /// Its confidence, when the recogniser gives one.
        confidence: Option<Permille>,
        /// When each word was said.
        times: Vec<WordTime>,
        /// The recogniser says its text is provisional.
        provisional: bool,
    },
    /// Live words of an open part.
    Live {
        /// The text.
        text: Spoken,
    },
    /// A placement.
    Placed(Proposal),
    /// The wish could not be done.
    Failed(WishFailed),
}
