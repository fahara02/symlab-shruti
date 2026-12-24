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

/// The answer to a wish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WishAnswer {
    /// A recogniser's final text for a part.
    Heard {
        /// The text.
        text: Spoken,
        /// Its confidence, when the recogniser gives one.
        confidence: Option<Permille>,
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
