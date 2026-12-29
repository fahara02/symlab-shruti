//! What is spent on providers that cost money: seconds of sound sent, per provider and per
//! tenant, per day (UTC days of the wall clock). A book is shared by every router of a
//! hub, so one dictation's router sees what another has spent.
//!
//! A provider whose day is spent, or a tenant whose day is spent on metered providers, is not
//! asked; an unmetered provider (an on-box recogniser) still is. When nothing is left to ask
//! because of the budget, the router answers `HearFailure::BudgetSpent`: the hub keeps the part
//! and asks again later, never drops it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Milliseconds in a day.
const DAY_MS: u64 = 86_400_000;

/// The daily limits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpendLimits {
    /// Seconds a day each metered provider may be sent, by name. A provider not named is not
    /// metered.
    pub provider_seconds: BTreeMap<String, u64>,
    /// Seconds a day one tenant may send to metered providers, all told; `None`: no limit.
    pub tenant_seconds: Option<u64>,
}

impl SpendLimits {
    /// The same limits with `provider` metered at `seconds` a day.
    #[must_use]
    pub fn provider(mut self, provider: &str, seconds: u64) -> SpendLimits {
        let _old = self.provider_seconds.insert(provider.to_owned(), seconds);
        self
    }

    /// The same limits with each tenant held to `seconds` a day on metered providers.
    #[must_use]
    pub const fn per_tenant(mut self, seconds: u64) -> SpendLimits {
        self.tenant_seconds = Some(seconds);
        self
    }
}

/// Spent so far, in milliseconds of sound.
#[derive(Debug, Default)]
struct Spent {
    day: u64,
    provider_ms: BTreeMap<String, u64>,
    tenant_ms: BTreeMap<String, u64>,
    /// Since the book was made, never reset: for statistics.
    total_ms: BTreeMap<String, u64>,
}

/// A shared book of what is spent. Cloning shares it.
#[derive(Clone, Debug)]
pub struct SpendBook {
    limits: SpendLimits,
    spent: Arc<Mutex<Spent>>,
}

impl SpendBook {
    /// A book holding to `limits`.
    #[must_use]
    pub fn new(limits: SpendLimits) -> SpendBook {
        SpendBook {
            limits,
            spent: Arc::new(Mutex::new(Spent::default())),
        }
    }

    /// Whether `provider` is metered.
    #[must_use]
    pub fn metered(&self, provider: &str) -> bool {
        self.limits.provider_seconds.contains_key(provider)
    }

    /// Whether `sound_ms` more may be sent to `provider` for `tenant` at `now_ms` (`at` is
    /// `(sound_ms, now_ms)`).
    #[must_use]
    pub fn allows(
        &self,
        provider: &str,
        tenant: Option<&str>,
        (sound_ms, now_ms): (u64, u64),
    ) -> bool {
        let Some(limit) = self.limits.provider_seconds.get(provider) else {
            return true;
        };
        let mut spent = self.lock(now_ms);
        let used = spent.provider_ms.entry(provider.to_owned()).or_default();
        if used.saturating_add(sound_ms) > limit.saturating_mul(1_000) {
            return false;
        }
        match (tenant, self.limits.tenant_seconds) {
            (Some(tenant), Some(limit)) => {
                let used = spent.tenant_ms.get(tenant).copied().unwrap_or(0);
                used.saturating_add(sound_ms) <= limit.saturating_mul(1_000)
            }
            _ => true,
        }
    }

    /// Notes `sound_ms` sent to `provider` for `tenant` at `now_ms` (`at` is `(sound_ms, now_ms)`).
    pub fn spend(&self, provider: &str, tenant: Option<&str>, (sound_ms, now_ms): (u64, u64)) {
        let metered = self.metered(provider);
        let mut spent = self.lock(now_ms);
        add(&mut spent.total_ms, provider, sound_ms);
        if !metered {
            return;
        }
        add(&mut spent.provider_ms, provider, sound_ms);
        if let Some(tenant) = tenant {
            add(&mut spent.tenant_ms, tenant, sound_ms);
        }
    }

    /// Milliseconds of sound sent to each provider since the book was made.
    #[must_use]
    pub fn sent_ms(&self) -> BTreeMap<String, u64> {
        self.spent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .total_ms
            .clone()
    }

    /// The book, its daily counts begun again when the day has changed.
    fn lock(&self, now_ms: u64) -> std::sync::MutexGuard<'_, Spent> {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        let day = now_ms.checked_div(DAY_MS).unwrap_or(0);
        if spent.day != day {
            spent.day = day;
            spent.provider_ms.clear();
            spent.tenant_ms.clear();
        }
        spent
    }
}

/// Adds `ms` to `name`'s count.
fn add(counts: &mut BTreeMap<String, u64>, name: &str, ms: u64) {
    let count = counts.entry(name.to_owned()).or_default();
    *count = count.saturating_add(ms);
}
