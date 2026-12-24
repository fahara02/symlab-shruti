//! The sound of one part: blocks addressed by offset, so frames may come in any order, and the
//! coverage that says which samples arrived. A slot is reused by later parts, never rebuilt.

use crate::base::units::{PartNo, SampleOffset, Samples, TimeMs};
use crate::sound::coverage::Coverage;

/// One slot of the sound store.
#[derive(Clone, Debug)]
pub struct PartSound {
    /// The part held, or `None` when the slot is free.
    pub part: Option<PartNo>,
    /// The part's first sample on the dictation's clock.
    pub start: SampleOffset,
    /// Block of the pool for each block-sized stretch of the part; `None` where nothing arrived.
    pub blocks: Vec<Option<u32>>,
    /// Which samples arrived.
    pub covered: Coverage,
    /// The length the client cut it at, once known.
    pub length: Option<Samples>,
    /// When the cut arrived.
    pub cut_at: Option<TimeMs>,
    /// When the last frame was taken.
    pub last_frame_at: TimeMs,
    /// The host heard a voice in it; true until a cut says otherwise (the safe side).
    pub voiced: bool,
}

impl PartSound {
    /// A free slot with room for `block_count` blocks and `range_count` ranges.
    #[must_use]
    pub fn reserved(block_count: usize, range_count: usize) -> PartSound {
        PartSound {
            part: None,
            start: SampleOffset(0),
            blocks: vec![None; block_count],
            covered: Coverage::with_capacity(range_count),
            length: None,
            cut_at: None,
            last_frame_at: TimeMs(0),
            voiced: true,
        }
    }

    /// True when the cut is known and every sample before it arrived.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.length
            .is_some_and(|length| self.covered.holds(0, length.0) || length.0 == 0)
    }

    /// Samples received so far without a hole from the start.
    #[must_use]
    pub fn contiguous(&self) -> Samples {
        Samples(self.covered.contiguous_end())
    }

    /// Opens the slot for a part.
    pub fn open(&mut self, part: PartNo, start: SampleOffset, now: TimeMs) {
        self.last_frame_at = now;
        self.part = Some(part);
        self.start = start;
        self.covered.clear();
        self.length = None;
        self.cut_at = None;
        self.voiced = true;
    }
}
