//! Two placers in turn: the first, and the second when the first fails. The usual pair is an
//! [`crate::AiPlacer`] first and `shruti_hear::RulePlace` second, so a model out of reach, too
//! slow or answering nonsense still leaves the words placed by rules.

use std::time::Instant;

use shruti_core::{Dictation, DurationMs, PlaceWish, Proposal, WishFailed};
use shruti_hear::Place;

/// The first placer, and the second when the first fails.
///
/// ```
/// use shruti_hear::RulePlace;
/// use shruti_place::{Description, RulePlacer};
/// use shruti_place_ai::Fallback;
///
/// let rules = || RulePlace::new(RulePlacer::new(Description::default()));
/// let placer = Fallback::new(rules(), rules());
/// assert_eq!(placer.fell_back(), 0);
/// ```
#[derive(Debug)]
pub struct Fallback<F, S> {
    first: F,
    second: S,
    fell_back: u64,
    last_failure: Option<WishFailed>,
}

impl<F: Place, S: Place> Fallback<F, S> {
    /// `first`, then `second` when `first` fails.
    #[must_use]
    pub fn new(first: F, second: S) -> Fallback<F, S> {
        Fallback {
            first,
            second,
            fell_back: 0,
            last_failure: None,
        }
    }

    /// Placements the second placer made because the first failed.
    #[must_use]
    pub fn fell_back(&self) -> u64 {
        self.fell_back
    }

    /// Why the first placer failed the last time it did.
    #[must_use]
    pub fn last_failure(&self) -> Option<WishFailed> {
        self.last_failure
    }

    /// The first placer.
    #[must_use]
    pub fn first(&self) -> &F {
        &self.first
    }

    /// The second placer.
    #[must_use]
    pub fn second(&self) -> &S {
        &self.second
    }
}

impl<F: Place, S: Place> Place for Fallback<F, S> {
    /// The first placer's proposal within `left`; when it fails, the second's, within what is
    /// left of `left` after the first.
    fn propose(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
        left: DurationMs,
    ) -> Result<Proposal, WishFailed> {
        let started = Instant::now();
        match self.first.propose(dictation, wish, left) {
            Ok(proposal) => Ok(proposal),
            Err(failure) => {
                self.last_failure = Some(failure);
                self.fell_back = self.fell_back.saturating_add(1);
                let spent = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let rest = DurationMs(left.0.saturating_sub(spent));
                self.second.propose(dictation, wish, rest)
            }
        }
    }
}
