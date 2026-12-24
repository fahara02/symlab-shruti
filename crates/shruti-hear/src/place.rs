//! What a placer is, for the driver: one purpose, to propose where the dictation's words go.
//! [`RulePlace`] adapts `shruti_place::RulePlacer`. A proposal is spans, never text; the core
//! checks it as a whole.

use shruti_core::{Dictation, DurationMs, PlaceWish, Proposal, WishFailed};
use shruti_place::RulePlacer;

/// A placer.
///
/// # Contract
///
/// It reads the dictation as it stands and proposes spans of heard words; it writes no word.
/// It returns before the wish's `until`, never panics, and gives a [`WishFailed`] when it
/// cannot propose. No heard word goes into a log or an error text.
pub trait Place {
    /// A proposal for the whole dictation.
    ///
    /// # Errors
    ///
    /// Why no proposal could be made.
    ///
    /// `left` is the time the core still gives the wish: a placer answers within it (an AI
    /// placer asks its model for no longer), and fails when it cannot.
    fn propose(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
        left: DurationMs,
    ) -> Result<Proposal, WishFailed>;
}

/// Places by rules: `shruti_place::RulePlacer` behind [`Place`].
#[derive(Clone, Debug)]
pub struct RulePlace {
    placer: RulePlacer,
}

impl RulePlace {
    /// Wraps a rule placer.
    #[must_use]
    pub fn new(placer: RulePlacer) -> RulePlace {
        RulePlace { placer }
    }
}

impl Place for RulePlace {
    fn propose(
        &mut self,
        dictation: &Dictation,
        _wish: &PlaceWish,
        _left: DurationMs,
    ) -> Result<Proposal, WishFailed> {
        Ok(self.placer.propose(dictation))
    }
}
