//! Writing a frame into a part's blocks. Blocks are taken from the pool as the frame reaches
//! them; the loop runs once per block the frame touches, a number bounded by the part's length.

use crate::model::command::Frame;
use crate::sound::part::PartSound;
use crate::sound::pool::BlockPool;

/// The block indices of the part that a frame touches.
fn touched(frame: &Frame, block_len: usize) -> std::ops::Range<usize> {
    let block_len = block_len.max(1);
    let first = usize::try_from(frame.offset.0).unwrap_or(usize::MAX);
    let end = first.saturating_add(frame.pcm.len());
    let first_block = first.checked_div(block_len).unwrap_or(0);
    let end_block = end
        .saturating_add(block_len.saturating_sub(1))
        .checked_div(block_len);
    first_block..end_block.unwrap_or(0)
}

/// The number of new blocks the frame needs.
#[must_use]
pub fn blocks_needed(slot: &PartSound, frame: &Frame, block_len: usize) -> usize {
    touched(frame, block_len)
        .filter(|index| !matches!(slot.blocks.get(*index), Some(Some(_))))
        .count()
}

/// Writes the frame into the part, taking blocks as needed, and records what arrived. The caller
/// has checked that the pool has the blocks and the coverage has the room.
pub fn write_frame(pool: &mut BlockPool, slot: &mut PartSound, frame: &Frame) {
    let block_len = pool.block_len().max(1);
    let frame_start = usize::try_from(frame.offset.0).unwrap_or(usize::MAX);
    for index in touched(frame, block_len) {
        let Some(block) = slot.blocks.get_mut(index) else {
            break;
        };
        let number = match block {
            Some(number) => *number,
            None => {
                let Some(taken) = pool.take() else { break };
                *block = Some(taken);
                taken
            }
        };
        let block_start = index.saturating_mul(block_len);
        let skip = frame_start.saturating_sub(block_start);
        let from = block_start.saturating_add(skip).saturating_sub(frame_start);
        let piece = frame.pcm.get(from..).unwrap_or(&[]);
        pool.write(number, skip, piece);
    }
    let count = u64::try_from(frame.pcm.len()).unwrap_or(u64::MAX);
    slot.covered
        .add(frame.offset.0, frame.offset.0.saturating_add(count));
}
