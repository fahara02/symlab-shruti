//! A latency histogram in milliseconds with fixed buckets, as Prometheus reads them.

use std::time::Duration;

/// The upper bounds of the buckets, in milliseconds: from a quick local model to a slow remote
/// one; longer goes to `+Inf` only.
pub const BUCKETS_MS: [u64; 11] = [
    10, 25, 50, 100, 250, 500, 1_000, 2_500, 5_000, 10_000, 30_000,
];

/// Counts per bucket, their sum and their count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Histogram {
    /// Observations at most each bound, not cumulative.
    pub within: [u64; 11],
    /// All observations.
    pub count: u64,
    /// Their sum in milliseconds.
    pub sum_ms: u64,
}

impl Histogram {
    /// Adds one observation.
    pub fn observe(&mut self, took: Duration) {
        let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        let bucket = BUCKETS_MS.iter().position(|bound| ms <= *bound);
        if let Some(slot) = bucket.and_then(|index| self.within.get_mut(index)) {
            *slot = slot.saturating_add(1);
        }
        self.count = self.count.saturating_add(1);
        self.sum_ms = self.sum_ms.saturating_add(ms);
    }

    /// `(le, cumulative count)` for every bucket, `+Inf` last.
    #[must_use]
    pub fn cumulative(&self) -> Vec<(String, u64)> {
        let mut total = 0_u64;
        let mut buckets: Vec<(String, u64)> = BUCKETS_MS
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

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-METRICS-002
    #[test]
    fn buckets_are_cumulative_and_inf_holds_everything() {
        let mut histogram = Histogram::default();
        histogram.observe(Duration::from_millis(7));
        histogram.observe(Duration::from_millis(300));
        histogram.observe(Duration::from_secs(60));
        let buckets = histogram.cumulative();
        assert_eq!(buckets.first(), Some(&("10".to_owned(), 1)));
        assert_eq!(buckets.get(5), Some(&("500".to_owned(), 2)));
        assert_eq!(buckets.last(), Some(&("+Inf".to_owned(), 3)));
        assert_eq!(histogram.sum_ms, 60_307);
    }
}
