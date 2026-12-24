//! The hub's clock. A journal outlives the process, so the hub needs moments that a new process
//! continues: [`WallClock`] reads milliseconds since 1970 and never goes back within a process.
//! The hub gives its clock to every dictation's driver too, so the events, deadlines and the
//! wait for clients count on one time line, also after a crash.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use shruti_core::TimeMs;
use shruti_hear::Clock;

/// A clock the hub and its drivers share.
pub type SharedClock = Arc<dyn Clock + Send + Sync>;

/// Milliseconds since 1970 on the computer's clock. When that clock is set back, the moment
/// stays where it was until the clock catches up.
#[derive(Debug, Default)]
pub struct WallClock {
    last_ms: AtomicU64,
}

impl WallClock {
    /// A wall clock.
    #[must_use]
    pub const fn new() -> WallClock {
        WallClock {
            last_ms: AtomicU64::new(0),
        }
    }
}

impl Clock for WallClock {
    fn now(&self) -> TimeMs {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        let previous = self.last_ms.fetch_max(since, Ordering::Relaxed);
        TimeMs(previous.max(since))
    }
}

/// The hub's clock in the box a driver's world holds.
pub(crate) struct DriverClock(pub(crate) SharedClock);

impl Clock for DriverClock {
    fn now(&self) -> TimeMs {
        self.0.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_clock_does_not_go_back() {
        let clock = WallClock::new();
        let first = clock.now();
        assert!(first.0 > 0);
        assert!(clock.now() >= first);
    }
}
