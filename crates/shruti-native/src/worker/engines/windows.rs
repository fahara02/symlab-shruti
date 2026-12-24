//! Where a clip longer than one model window is cut, in whole numbers only. Each cut is made at
//! the quietest 20 ms frame within the last second before the window's end, so a word is less
//! likely to be split; a tail window shorter than half a second that is near-silent is dropped,
//! since a model asked to hear a short stretch of nothing invents text.

use std::ops::Range;

/// Samples in one 20 ms frame at 16 kHz.
const FRAME_SAMPLES: usize = 320;

/// The stretch before a window's end searched for the quietest frame: 1 s at 16 kHz.
const SEARCH_SAMPLES: usize = 16_000;

/// A tail window shorter than this, 0.5 s at 16 kHz, is dropped when it is near-silent.
const SHORT_TAIL_SAMPLES: usize = 8_000;

/// The mean square of a near-silent stretch: a root mean square of 100 in 32,768, about -50 dB
/// below full scale.
const QUIET_MEAN_SQUARE: u64 = 10_000;

/// The windows of a clip of 16 kHz samples, each at most `window` samples long, in order, each
/// sample in at most one of them. `window` is longer than the one second searched for a cut.
pub(crate) fn windows(pcm: &[i16], window: usize) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0_usize;
    // Bounded: every window but the last takes at least `window - SEARCH_SAMPLES` samples, so
    // there are at most as many windows as samples.
    for _ in 0..pcm.len() {
        let left = pcm.len().saturating_sub(start);
        if left == 0 {
            break;
        }
        if left <= window {
            let tail = pcm.get(start..).unwrap_or_default();
            if left >= SHORT_TAIL_SAMPLES || !near_silent(tail) {
                found.push(start..pcm.len());
            }
            break;
        }
        let end = start.saturating_add(window);
        let cut = quietest_cut(pcm, end)
            .filter(|cut| *cut > start)
            .unwrap_or(end);
        found.push(start..cut);
        start = cut;
    }
    found
}

/// The end of the quietest 20 ms frame of the second that ends at `end`; on a tie the latest,
/// so windows stay long. `None` when there is no whole second before `end`.
fn quietest_cut(pcm: &[i16], end: usize) -> Option<usize> {
    let first = end.checked_sub(SEARCH_SAMPLES)?;
    let mut best: Option<(u64, usize)> = None;
    let frames = pcm
        .get(first..end)?
        .as_chunks::<FRAME_SAMPLES>()
        .0
        .iter()
        .rev();
    for (back, frame) in frames.enumerate() {
        let cut = end.checked_sub(back.checked_mul(FRAME_SAMPLES)?)?;
        let energy = energy(frame);
        if best.is_none_or(|(quietest, _)| energy < quietest) {
            best = Some((energy, cut));
        }
    }
    best.map(|(_, cut)| cut)
}

/// The sum of the squares of the samples, saturating.
fn energy(samples: &[i16]) -> u64 {
    samples.iter().fold(0_u64, |sum, sample| {
        let size = u64::from(sample.unsigned_abs());
        sum.saturating_add(size.saturating_mul(size))
    })
}

/// True when the stretch's mean square is below [`QUIET_MEAN_SQUARE`].
fn near_silent(samples: &[i16]) -> bool {
    let count = u64::try_from(samples.len()).unwrap_or(u64::MAX);
    energy(samples) < QUIET_MEAN_SQUARE.saturating_mul(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 80_000;

    fn loud(samples: usize) -> Vec<i16> {
        (0..samples)
            .map(|index| if index % 2 == 0 { 8_000 } else { -8_000 })
            .collect()
    }

    // covers: REQ-TFLITE-006
    #[test]
    fn a_long_clip_is_cut_at_the_quietest_frame_of_the_last_second() {
        let mut pcm = loud(200_000);
        // A quiet 20 ms frame 0.5 s before the first 5 s boundary.
        pcm[71_680..72_000].fill(3);
        let found = windows(&pcm, WINDOW);
        assert_eq!(found[0], 0..72_000);
        assert_eq!(found[1].start, 72_000);
        assert!(found.iter().all(|window| window.len() <= WINDOW));
        let heard: usize = found.iter().map(Range::len).sum();
        assert_eq!(heard, pcm.len(), "each sample once, none lost");
    }

    // covers: REQ-TFLITE-006
    #[test]
    fn without_a_quieter_frame_the_cut_is_at_the_boundary() {
        let found = windows(&loud(170_000), WINDOW);
        assert_eq!(found, vec![0..80_000, 80_000..160_000, 160_000..170_000]);
    }

    // covers: REQ-TFLITE-006
    #[test]
    fn a_short_near_silent_tail_is_dropped_and_a_short_loud_one_heard() {
        let mut pcm = loud(80_000);
        pcm.extend(std::iter::repeat_n(40, 4_000));
        assert_eq!(windows(&pcm, WINDOW), vec![0..80_000]);
        let mut pcm = loud(80_000);
        pcm.extend(loud(4_000));
        assert_eq!(windows(&pcm, WINDOW), vec![0..80_000, 80_000..84_000]);
        let mut pcm = loud(80_000);
        pcm.extend(std::iter::repeat_n(0, 9_000));
        assert_eq!(
            windows(&pcm, WINDOW).len(),
            2,
            "a quiet tail of 0.5 s or more is heard"
        );
        assert_eq!(windows(&[], WINDOW), Vec::<Range<usize>>::new());
    }
}
