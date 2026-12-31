//! How the router chooses (its settings) and what it knows of each provider's health.

use std::collections::BTreeMap;

use shruti_core::TimeMs;
use shruti_hear::HearFailure;

/// Failures in a row that open a provider's circuit, by default.
pub const OPEN_AFTER_DEFAULT: u32 = 3;
/// How long an open circuit stays open, by default.
pub const COOL_DOWN_DEFAULT_MS: u64 = 30_000;
/// How long a provider that refused its key is set aside, by default: ten minutes.
pub const AUTH_COOL_DOWN_DEFAULT_MS: u64 = 600_000;
/// The longest a provider is set aside for its quota, whatever its `Retry-After` says.
pub const QUOTA_WAIT_MAX_MS: u64 = 3_600_000;
/// The least budget worth giving a provider.
pub const BUDGET_MIN_MS: u64 = 200;

/// How the router chooses.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RouterSettings {
    /// Provider names by language code, in the order they are asked. `*` is any language not
    /// named.
    pub order: BTreeMap<String, Vec<String>>,
    /// Ask the next provider as well when the first has not answered by then; `None`: never.
    pub hedge_after_ms: Option<u64>,
    /// Failures in a row that open a circuit.
    pub open_after: u32,
    /// How long an open circuit stays open.
    pub cool_down_ms: u64,
    /// How long a provider that refused its key is set aside.
    pub auth_cool_down_ms: u64,
}

impl RouterSettings {
    /// Every provider in this order for every language; no hedging.
    #[must_use]
    pub fn in_order(names: &[&str]) -> RouterSettings {
        let mut order = BTreeMap::new();
        let _old = order.insert(
            "*".to_owned(),
            names.iter().map(|name| (*name).to_owned()).collect(),
        );
        RouterSettings {
            order,
            hedge_after_ms: None,
            open_after: OPEN_AFTER_DEFAULT,
            cool_down_ms: COOL_DOWN_DEFAULT_MS,
            auth_cool_down_ms: AUTH_COOL_DOWN_DEFAULT_MS,
        }
    }

    /// The same settings with these providers, in order, for `language` (`*`: any other).
    #[must_use]
    pub fn for_language(mut self, language: &str, names: &[&str]) -> RouterSettings {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        let _old = self.order.insert(language.to_owned(), names);
        self
    }

    /// The same settings, hedging a provider that has not answered after `ms`.
    #[must_use]
    pub const fn hedging_after(mut self, ms: u64) -> RouterSettings {
        self.hedge_after_ms = Some(ms);
        self
    }

    /// The same settings, opening a circuit after `failures` in a row for `cool_down_ms`.
    #[must_use]
    pub const fn opening_after(mut self, failures: u32, cool_down_ms: u64) -> RouterSettings {
        self.open_after = failures;
        self.cool_down_ms = cool_down_ms;
        self
    }

    /// The same settings, setting a provider that refuses its key aside for `ms`.
    #[must_use]
    pub const fn setting_aside_on_auth(mut self, ms: u64) -> RouterSettings {
        self.auth_cool_down_ms = ms;
        self
    }
}

/// What the router knows of one provider's health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Health {
    /// Failures since its last answer.
    pub failures_in_row: u32,
    /// Its circuit is open until then.
    pub open_until: Option<TimeMs>,
    /// Answers given.
    pub answered: u64,
    /// Failures, all told.
    pub failed: u64,
    /// Times it was hedged against.
    pub hedged: u64,
    /// Why it was set aside at once (a key refused, a quota used up), while its circuit is open
    /// for that.
    pub aside_for: Option<HearFailure>,
}

/// Notes an answer or a failure in a provider's health at `now`: a failure that sets it aside
/// (`aside_ms`) opens its circuit at once; others open it after `open_after` in a row, for
/// `cool_down` milliseconds. The clip's own fault says nothing of the provider's health.
pub(super) fn note_health(
    health: &mut Health,
    outcome: Result<(), HearFailure>,
    (now, aside_ms): (TimeMs, Option<u64>),
    (open_after, cool_down): (u32, u64),
) {
    match outcome {
        Ok(()) => {
            health.failures_in_row = 0;
            health.open_until = None;
            health.aside_for = None;
            health.answered = health.answered.saturating_add(1);
        }
        Err(HearFailure::EmptyClip | HearFailure::Refused) => {}
        Err(HearFailure::Rejected { status }) if !matches!(status, 404 | 405) => {}
        Err(why) => {
            health.failures_in_row = health.failures_in_row.saturating_add(1);
            health.failed = health.failed.saturating_add(1);
            if let Some(ms) = aside_ms {
                health.open_until = Some(TimeMs(now.0.saturating_add(ms)));
                health.aside_for = Some(why);
            } else if health.failures_in_row >= open_after {
                health.open_until = Some(TimeMs(now.0.saturating_add(cool_down)));
            }
        }
    }
}
