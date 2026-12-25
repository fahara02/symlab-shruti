//! The block pool: the room for one dictation's sound, bounded when it starts and reused. Blocks
//! are made as sound needs them, never more than the bound (`kept_sound_ms_max`), so a dictation
//! that keeps little sound holds little memory (REQ-PERF-004). Blocks given back are reused
//! before new ones are made, so the room grows only to the most sound ever kept at once.

/// Fixed-size blocks of samples and the list of free ones.
#[derive(Clone)]
pub struct BlockPool {
    samples: Vec<i16>,
    free: Vec<u32>,
    made: u32,
    block_len: usize,
    block_count: usize,
}

impl BlockPool {
    /// A pool of at most `block_count` blocks of `block_len` samples; none is made yet.
    #[must_use]
    pub fn new(block_count: u32, block_len: usize) -> BlockPool {
        BlockPool {
            samples: Vec::new(),
            free: Vec::new(),
            made: 0,
            block_len,
            block_count: usize::try_from(block_count).unwrap_or(0),
        }
    }

    /// Samples in one block.
    #[must_use]
    pub fn block_len(&self) -> usize {
        self.block_len
    }

    /// Blocks in the pool.
    #[must_use]
    pub fn block_count(&self) -> usize {
        self.block_count
    }

    /// Blocks not in use: given back, or not made yet.
    #[must_use]
    pub fn free_count(&self) -> usize {
        let unmade = self
            .block_count
            .saturating_sub(usize::try_from(self.made).unwrap_or(usize::MAX));
        self.free.len().saturating_add(unmade)
    }

    /// Samples the pool holds room for now; never more than the bound.
    #[must_use]
    #[cfg(test)]
    pub fn room(&self) -> usize {
        self.samples.capacity()
    }

    /// Takes a free block, or `None` when all are in use. A block given back is taken first;
    /// else the next block is made, the room growing by doubling but never past the bound.
    /// The blocks are handed out in the same order as when all were made at the start.
    pub fn take(&mut self) -> Option<u32> {
        if let Some(block) = self.free.pop() {
            return Some(block);
        }
        if usize::try_from(self.made).unwrap_or(usize::MAX) >= self.block_count {
            return None;
        }
        let total = self.block_count.saturating_mul(self.block_len);
        let needed = self.samples.len().saturating_add(self.block_len);
        if needed > self.samples.capacity() {
            let room = self
                .samples
                .capacity()
                .saturating_mul(2)
                .max(needed)
                .min(total);
            self.samples
                .reserve_exact(room.saturating_sub(self.samples.len()));
        }
        self.samples.resize(needed, 0);
        let block = self.made;
        self.made = self.made.saturating_add(1);
        Some(block)
    }

    /// Gives a block back. A block given back twice, or never made, would be a bug; it is
    /// ignored.
    pub fn give_back(&mut self, block: u32) {
        if block < self.made && !self.free.contains(&block) {
            self.free.push(block);
        }
    }

    /// The samples of a block.
    #[must_use]
    pub fn block(&self, block: u32) -> &[i16] {
        let range = self.range_of(block);
        self.samples.get(range).unwrap_or(&[])
    }

    /// Writes `samples` into a block from position `at`; what does not fit is left out.
    pub fn write(&mut self, block: u32, at: usize, samples: &[i16]) {
        let range = self.range_of(block);
        let Some(target) = self.samples.get_mut(range) else {
            return;
        };
        let Some(window) = target.get_mut(at..) else {
            return;
        };
        let count = window.len().min(samples.len());
        if let (Some(into), Some(from)) = (window.get_mut(..count), samples.get(..count)) {
            into.copy_from_slice(from);
        }
    }

    /// The positions of a block in the samples.
    fn range_of(&self, block: u32) -> std::ops::Range<usize> {
        let first = usize::try_from(block)
            .unwrap_or(usize::MAX)
            .saturating_mul(self.block_len);
        first..first.saturating_add(self.block_len)
    }
}

impl std::fmt::Debug for BlockPool {
    /// Counts only: the samples are private sound (guarantee 12).
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BlockPool")
            .field("block_len", &self.block_len)
            .field("block_count", &self.block_count)
            .field("made", &self.made)
            .field("free", &self.free_count())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::BlockPool;

    // covers: REQ-PERF-004
    #[test]
    fn room_is_made_as_blocks_are_taken_and_never_past_the_bound() {
        let mut pool = BlockPool::new(10, 100);
        assert_eq!(pool.room(), 0);
        assert_eq!(pool.free_count(), 10);
        let first = pool.take();
        assert_eq!(first, Some(0));
        assert!(pool.room() >= 100 && pool.room() < 1_000);
        let taken: Vec<Option<u32>> = (0..9).map(|_| pool.take()).collect();
        assert_eq!(taken, (1..10).map(Some).collect::<Vec<_>>());
        assert_eq!(pool.take(), None);
        assert_eq!(pool.free_count(), 0);
        assert!(pool.room() <= 1_000, "room {} past the bound", pool.room());
    }

    // covers: REQ-PERF-004
    #[test]
    fn blocks_given_back_are_taken_first_in_the_order_of_a_pool_made_whole() {
        let mut pool = BlockPool::new(4, 10);
        let _blocks: Vec<Option<u32>> = (0..3).map(|_| pool.take()).collect();
        pool.give_back(1);
        pool.give_back(1);
        pool.give_back(3);
        assert_eq!(pool.free_count(), 2);
        assert_eq!(pool.take(), Some(1));
        assert_eq!(pool.take(), Some(3));
        assert_eq!(pool.take(), None);
        pool.write(3, 2, &[7, 8]);
        assert_eq!(pool.block(3).get(2..4), Some(&[7_i16, 8][..]));
    }
}
