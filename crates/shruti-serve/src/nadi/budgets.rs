//! The budgets (P1 to P17) the hub can measure or is told, with their fixed bucket bounds written
//! here as constants, so every hub and every scrape uses the same buckets. Durations are whole
//! milliseconds (microseconds for one frame's handling); nothing here holds text or ids.

use std::collections::BTreeMap;

/// P1, click to first frame journalled (browser), in milliseconds.
pub const CLICK_TO_FIRST_FRAME_MS: [u64; 10] =
    [50, 100, 200, 300, 500, 750, 1_000, 2_000, 5_000, 10_000];
/// Stop to drained (browser), in milliseconds.
pub const STOP_TO_DRAINED_MS: [u64; 10] = [
    100, 250, 500, 1_000, 2_000, 5_000, 10_000, 30_000, 60_000, 300_000,
];
/// P2, part start to its first live words (hub), in milliseconds.
pub const SPEECH_TO_LIVE_WORDS_MS: [u64; 10] = [
    100, 250, 500, 750, 1_000, 1_500, 2_000, 3_000, 5_000, 10_000,
];
/// P3, part end (its cut) to its record line saved (the committer's ack), in milliseconds.
pub const PART_END_TO_SAVED_MS: [u64; 10] = [
    100, 250, 500, 1_000, 2_000, 5_000, 10_000, 30_000, 60_000, 300_000,
];
/// P4, network back to resumed (browser and hub), in milliseconds.
pub const BACK_TO_RESUMED_MS: [u64; 10] = [
    100, 250, 500, 1_000, 2_000, 5_000, 10_000, 30_000, 60_000, 300_000,
];
/// P12, one sound frame's handling in the hub, in microseconds.
pub const FRAME_HANDLING_US: [u64; 10] = [
    50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 100_000,
];
/// P13, restart to the first resumed frame, in milliseconds.
pub const RESTART_TO_RESUMED_MS: [u64; 10] = [
    500, 1_000, 2_000, 3_000, 5_000, 10_000, 20_000, 30_000, 60_000, 300_000,
];
/// P14, consent withdrawn to everything stopped, in milliseconds.
pub const CONSENT_TO_STOPPED_MS: [u64; 10] =
    [10, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000, 30_000];

/// Counts per bucket of fixed bounds, their sum and their count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buckets {
    /// The upper bounds.
    pub bounds: &'static [u64],
    /// Observations at most each bound and above the one before, not cumulative.
    pub within: Vec<u64>,
    /// All observations.
    pub count: u64,
    /// Their sum.
    pub sum: u64,
}

impl Buckets {
    /// No observations yet.
    #[must_use]
    pub fn new(bounds: &'static [u64]) -> Buckets {
        Buckets {
            bounds,
            within: vec![0; bounds.len()],
            count: 0,
            sum: 0,
        }
    }

    /// Adds one observation; above the last bound it counts in `+Inf` only.
    pub fn observe(&mut self, value: u64) {
        let bucket = self.bounds.iter().position(|bound| value <= *bound);
        if let Some(slot) = bucket.and_then(|index| self.within.get_mut(index)) {
            *slot = slot.saturating_add(1);
        }
        self.count = self.count.saturating_add(1);
        self.sum = self.sum.saturating_add(value);
    }

    /// `(le, cumulative count)` for every bound, `+Inf` last.
    #[must_use]
    pub fn cumulative(&self) -> Vec<(String, u64)> {
        let mut total = 0_u64;
        let mut buckets: Vec<(String, u64)> = self
            .bounds
            .iter()
            .zip(self.within.iter())
            .map(|(bound, within)| {
                total = total.saturating_add(*within);
                (bound.to_string(), total)
            })
            .collect();
        buckets.push(("+Inf".to_owned(), self.count));
        buckets
    }
}

/// Everything measured of the budgets.
#[derive(Clone, Debug)]
pub struct Budgets {
    /// P1.
    pub click_to_first_frame: Buckets,
    /// Stop to drained, from the browser.
    pub stop_to_drained: Buckets,
    /// P2.
    pub speech_to_live_words: Buckets,
    /// P3.
    pub part_end_to_saved: Buckets,
    /// P4 as the browser measured it.
    pub back_to_resumed_browser: Buckets,
    /// P4 as the hub measured it: a speaker attached again to its first frame.
    pub back_to_resumed_hub: Buckets,
    /// P12.
    pub frame_handling: Buckets,
    /// P13.
    pub restart_to_resumed: Buckets,
    /// P14.
    pub consent_to_stopped: Buckets,
    /// P5: the last catch-up speed a device reported, in thousandths of real time.
    pub catch_up_permille: Option<u64>,
    /// P6: samples missing (never arrived), from `missing` events and gaps in parts.
    pub samples_missing: u64,
    /// P7: duplicates the committer refused.
    pub duplicates_refused: u64,
    /// P7: duplicates that got through the committer (must stay 0).
    pub duplicates_passed: u64,
    /// P8: long tasks devices reported.
    pub long_tasks: u64,
    /// P17: live words emitted.
    pub live_words_emitted: u64,
    /// P17: live words already shown that were rewritten.
    pub live_words_rewritten: u64,
    /// Device stats reports taken.
    pub device_reports: u64,
    /// Samples devices judged silent and never sent.
    pub silent_samples: u64,
    /// Parts devices discarded, by why (`silent`, `short`).
    pub discarded: BTreeMap<&'static str, u64>,
    /// Reconnects devices reported.
    pub reconnects: u64,
    /// Alerts raised, by budget.
    pub alerts: BTreeMap<&'static str, u64>,
}

impl Default for Budgets {
    fn default() -> Budgets {
        Budgets {
            click_to_first_frame: Buckets::new(&CLICK_TO_FIRST_FRAME_MS),
            stop_to_drained: Buckets::new(&STOP_TO_DRAINED_MS),
            speech_to_live_words: Buckets::new(&SPEECH_TO_LIVE_WORDS_MS),
            part_end_to_saved: Buckets::new(&PART_END_TO_SAVED_MS),
            back_to_resumed_browser: Buckets::new(&BACK_TO_RESUMED_MS),
            back_to_resumed_hub: Buckets::new(&BACK_TO_RESUMED_MS),
            frame_handling: Buckets::new(&FRAME_HANDLING_US),
            restart_to_resumed: Buckets::new(&RESTART_TO_RESUMED_MS),
            consent_to_stopped: Buckets::new(&CONSENT_TO_STOPPED_MS),
            catch_up_permille: None,
            samples_missing: 0,
            duplicates_refused: 0,
            duplicates_passed: 0,
            long_tasks: 0,
            live_words_emitted: 0,
            live_words_rewritten: 0,
            device_reports: 0,
            silent_samples: 0,
            discarded: BTreeMap::new(),
            reconnects: 0,
            alerts: BTreeMap::new(),
        }
    }
}

/// Adds to a count.
pub fn add(count: &mut u64, by: u64) {
    *count = count.saturating_add(by);
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-NADI-004
    #[test]
    fn buckets_have_fixed_bounds_are_cumulative_and_inf_holds_everything() {
        let mut buckets = Buckets::new(&FRAME_HANDLING_US);
        buckets.observe(10);
        buckets.observe(300);
        buckets.observe(1_000_000);
        let cumulative = buckets.cumulative();
        assert_eq!(cumulative.first(), Some(&("50".to_owned(), 1)));
        assert_eq!(cumulative.get(3), Some(&("500".to_owned(), 2)));
        assert_eq!(cumulative.last(), Some(&("+Inf".to_owned(), 3)));
        assert_eq!(buckets.sum, 1_000_310);
        for bounds in [
            &CLICK_TO_FIRST_FRAME_MS[..],
            &STOP_TO_DRAINED_MS,
            &SPEECH_TO_LIVE_WORDS_MS,
            &PART_END_TO_SAVED_MS,
            &BACK_TO_RESUMED_MS,
            &FRAME_HANDLING_US,
            &RESTART_TO_RESUMED_MS,
            &CONSENT_TO_STOPPED_MS,
        ] {
            assert!(bounds.windows(2).all(|pair| pair[0] < pair[1]), "rising");
        }
    }
}
