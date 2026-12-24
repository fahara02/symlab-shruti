//! The clock the driver reads. The core has none; the driver needs one to give each command its
//! moment and each recogniser its budget. Tests use [`FakeClock`], which moves only when told.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use shruti_core::{DurationMs, TimeMs};

/// A clock: one purpose, the moment now.
///
/// # Contract
///
/// Never goes back: each reading is at least the one before. It never panics.
pub trait Clock {
    /// The moment now, in milliseconds on this clock.
    fn now(&self) -> TimeMs;
}

/// The computer's steady clock, counting from the moment it was made. It does not jump when the
/// wall clock is set.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    /// A clock at 0 now.
    #[must_use]
    pub fn new() -> SystemClock {
        SystemClock {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> SystemClock {
        SystemClock::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> TimeMs {
        let elapsed = self.start.elapsed().as_millis();
        TimeMs(u64::try_from(elapsed).unwrap_or(u64::MAX))
    }
}

/// A clock that moves only when told. Clones share one moment, so a test and a fake recogniser
/// can both move it.
#[derive(Clone, Debug, Default)]
pub struct FakeClock {
    now_ms: Arc<Mutex<u64>>,
}

impl FakeClock {
    /// A clock at this moment.
    #[must_use]
    pub fn at(moment: TimeMs) -> FakeClock {
        FakeClock {
            now_ms: Arc::new(Mutex::new(moment.0)),
        }
    }

    /// Moves the clock forward.
    pub fn advance(&self, duration: DurationMs) {
        let mut now = self.now_ms.lock().unwrap_or_else(PoisonError::into_inner);
        *now = now.saturating_add(duration.0);
    }

    /// Moves the clock to a moment; a moment before now leaves it where it is.
    pub fn set(&self, moment: TimeMs) {
        let mut now = self.now_ms.lock().unwrap_or_else(PoisonError::into_inner);
        *now = (*now).max(moment.0);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> TimeMs {
        TimeMs(*self.now_ms.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fake_clock_moves_forward_only() {
        let clock = FakeClock::at(TimeMs(100));
        let shared = clock.clone();
        shared.advance(DurationMs(50));
        assert_eq!(clock.now(), TimeMs(150));
        clock.set(TimeMs(10));
        assert_eq!(clock.now(), TimeMs(150));
        clock.set(TimeMs(400));
        assert_eq!(shared.now(), TimeMs(400));
    }

    #[test]
    fn the_system_clock_does_not_go_back() {
        let clock = SystemClock::new();
        let first = clock.now();
        assert!(clock.now() >= first);
    }
}
