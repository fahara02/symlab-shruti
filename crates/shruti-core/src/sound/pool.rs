//! The block pool: all room for one dictation's sound, reserved when it starts and reused. A
//! frame takes blocks from it and never allocates (NASA rule 3, as adapted in CONTRIBUTING.md).

/// Fixed-size blocks of samples and the list of free ones.
#[derive(Clone)]
pub struct BlockPool {
    samples: Vec<i16>,
    free: Vec<u32>,
    block_len: usize,
    block_count: usize,
}

impl BlockPool {
    /// Reserves `block_count` blocks of `block_len` samples.
    #[must_use]
    pub fn new(block_count: u32, block_len: usize) -> BlockPool {
        let total = usize::try_from(block_count)
            .unwrap_or(0)
            .saturating_mul(block_len);
        BlockPool {
            samples: vec![0; total],
            free: (0..block_count).rev().collect(),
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

    /// Blocks not in use.
    #[must_use]
    pub fn free_count(&self) -> usize {
        self.free.len()
    }

    /// Takes a free block, or `None` when all are in use.
    pub fn take(&mut self) -> Option<u32> {
        self.free.pop()
    }

    /// Gives a block back. A block given back twice would be a bug; it is ignored.
    pub fn give_back(&mut self, block: u32) {
        if self.free.len() < self.free.capacity() && !self.free.contains(&block) {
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
            .field("free", &self.free.len())
            .finish()
    }
}
