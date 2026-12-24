//! How a worker is supervised, and the restart budget: at most so many starts in a window of
//! time, so a worker that dies at once on every start does not take the computer with it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How a worker is supervised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Supervision {
    /// Time a worker has from its start to ready: loading its model.
    pub start_budget: Duration,
    /// Starts allowed within one window, the first included.
    pub starts_max: u32,
    /// The window the starts are counted in.
    pub start_window: Duration,
    /// Time a worker asked to stop has before it is killed.
    pub stop_grace: Duration,
}

impl Default for Supervision {
    /// A start budget of 30 s (a large model from a slow disk), 5 starts a minute, and 200 ms
    /// for a polite stop.
    fn default() -> Supervision {
        Supervision {
            start_budget: Duration::from_secs(30),
            starts_max: 5,
            start_window: Duration::from_secs(60),
            stop_grace: Duration::from_millis(200),
        }
    }
}

/// The starts within the window.
#[derive(Clone, Debug)]
pub(crate) struct Restarts {
    starts_max: u32,
    window: Duration,
    recent: VecDeque<Instant>,
}

impl Restarts {
    /// No start yet.
    pub(crate) fn new(supervision: Supervision) -> Restarts {
        Restarts {
            starts_max: supervision.starts_max,
            window: supervision.start_window,
            recent: VecDeque::new(),
        }
    }

    /// True, and counted, when a start at `now` is within the budget.
    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        while let Some(oldest) = self.recent.front() {
            if now.saturating_duration_since(*oldest) < self.window {
                break;
            }
            let _gone = self.recent.pop_front();
        }
        let within = u32::try_from(self.recent.len()).is_ok_and(|count| count < self.starts_max);
        if within {
            self.recent.push_back(now);
        }
        within
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_are_bounded_within_the_window_and_allowed_again_after_it() {
        let supervision = Supervision {
            starts_max: 2,
            start_window: Duration::from_secs(10),
            ..Supervision::default()
        };
        let mut restarts = Restarts::new(supervision);
        let start = Instant::now();
        assert!(restarts.allow(start));
        assert!(restarts.allow(start + Duration::from_secs(1)));
        assert!(!restarts.allow(start + Duration::from_secs(2)));
        assert!(restarts.allow(start + Duration::from_secs(10)));
        assert!(!restarts.allow(start + Duration::from_secs(10)));
    }
}
