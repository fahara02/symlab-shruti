//! Which samples of a part arrived: sorted, separate ranges. Holes between them are gaps.

/// Received ranges `[start, end)` of one part, sorted and never touching.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    ranges: Vec<(u64, u64)>,
}

impl Coverage {
    /// Coverage with room for `capacity` ranges, reserved now.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Coverage {
        Coverage {
            ranges: Vec::with_capacity(capacity),
        }
    }

    /// Forgets every range and keeps the room.
    pub fn clear(&mut self) {
        self.ranges.clear();
    }

    /// The end of the last range, or 0.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.ranges.last().map_or(0, |range| range.1)
    }

    /// The end of the range starting at 0, or 0: everything before it arrived.
    #[must_use]
    pub fn contiguous_end(&self) -> u64 {
        match self.ranges.first() {
            Some((0, end)) => *end,
            Some(_) | None => 0,
        }
    }

    /// True when every sample of `[start, end)` arrived.
    #[must_use]
    pub fn holds(&self, start: u64, end: u64) -> bool {
        self.ranges
            .iter()
            .any(|(low, high)| *low <= start && end <= *high)
    }

    /// The ranges.
    #[cfg(test)]
    #[must_use]
    pub fn ranges(&self) -> &[(u64, u64)] {
        &self.ranges
    }

    /// True when adding `[start, end)` would need more room than was reserved.
    #[must_use]
    pub fn would_overflow(&self, start: u64, end: u64) -> bool {
        let touching = self
            .ranges
            .iter()
            .filter(|(low, high)| *low <= end && start <= *high);
        touching.count() == 0 && self.ranges.len() >= self.ranges.capacity()
    }

    /// Adds `[start, end)`, merging every range it touches. Allocates nothing when the room
    /// suffices; callers check `would_overflow` first.
    pub fn add(&mut self, start: u64, end: u64) {
        let mut low = start;
        let mut high = end;
        self.ranges.retain(|(range_low, range_high)| {
            let touches = *range_low <= end && start <= *range_high;
            if touches {
                low = low.min(*range_low);
                high = high.max(*range_high);
            }
            !touches
        });
        let at = self
            .ranges
            .iter()
            .position(|(range_low, _)| *range_low > low);
        self.ranges
            .insert(at.unwrap_or(self.ranges.len()), (low, high));
    }

    /// The holes in `[0, length)`, in order.
    #[must_use]
    pub fn holes(&self, length: u64) -> Vec<(u64, u64)> {
        let mut holes = Vec::new();
        let mut cursor = 0;
        for (low, high) in &self.ranges {
            if *low > cursor && cursor < length {
                holes.push((cursor, (*low).min(length)));
            }
            cursor = cursor.max(*high);
        }
        if cursor < length {
            holes.push((cursor, length));
        }
        holes
    }
}

#[cfg(test)]
mod tests {
    use super::Coverage;

    // covers: REQ-ORDER-002
    #[test]
    fn swapped_ranges_join_and_leave_no_hole() {
        let mut coverage = Coverage::with_capacity(4);
        coverage.add(100, 200);
        coverage.add(0, 100);
        assert_eq!(coverage.ranges(), &[(0, 200)]);
        assert!(coverage.holes(200).is_empty());
    }

    #[test]
    fn holes_are_reported_exactly() {
        let mut coverage = Coverage::with_capacity(4);
        coverage.add(0, 10);
        coverage.add(20, 30);
        assert_eq!(coverage.holes(40), vec![(10, 20), (30, 40)]);
    }
}
