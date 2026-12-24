//! Swarm testing: every seed draws its own fault rates, and any fault may be switched off
//! altogether. A fixed mix of faults lets some faults hide others; seeds with only a few kinds of
//! fault reach situations a fixed mix rarely does (Groce et al., "Swarm testing", 2012).

use super::rng::Rng;

/// Fault rates of one run, in thousandths.
#[derive(Clone, Copy, Debug)]
pub struct Swarm {
    pub part_lost: u64,
    pub frames_swapped: u64,
    pub frame_lost: u64,
    pub frame_late: u64,
    pub frame_doubled: u64,
    pub part_discarded: u64,
    pub cut_doubled: u64,
    pub crash: u64,
    pub live_fails: u64,
    /// Weights of the recognisers' behaviours, in the order of `Behaviour`.
    pub behaviours: [u64; 9],
    /// Weights of the placer's answers: hangs, fails, wrong, everything, everything with
    /// the words of open questions.
    pub placer: [u64; 5],
}

impl Swarm {
    /// Draws the rates of one run. Each fault is off with a chance of one in three; otherwise
    /// its rate lies between none and twice its usual rate.
    pub fn draw(rng: &mut Rng) -> Swarm {
        let mut rate = |usual: u64| {
            if rng.chance(333) {
                0
            } else {
                rng.between(0, usual * 2)
            }
        };
        let part_lost = rate(30);
        let frames_swapped = rate(60);
        let frame_lost = rate(40);
        let frame_late = rate(50);
        let frame_doubled = rate(80);
        let part_discarded = rate(30);
        let cut_doubled = rate(100);
        let crash = rate(300);
        let live_fails = rate(100);
        let mut weight = |usual: u64| {
            if rng.chance(250) {
                0
            } else {
                rng.between(1, usual * 2)
            }
        };
        let mut behaviours = [0; 9];
        for (slot, usual) in behaviours
            .iter_mut()
            .zip([30, 10, 10, 10, 10, 10, 10, 10, 6])
        {
            *slot = weight(usual);
        }
        behaviours[0] = behaviours[0].max(1);
        let mut placer = [0; 5];
        for (slot, usual) in placer.iter_mut().zip([10, 10, 10, 40, 30]) {
            *slot = weight(usual);
        }
        placer[3] = placer[3].max(1);
        Swarm {
            part_lost,
            frames_swapped,
            frame_lost,
            frame_late,
            frame_doubled,
            part_discarded,
            cut_doubled,
            crash,
            live_fails,
            behaviours,
            placer,
        }
    }
}

/// An index drawn by weight; the weights must not all be zero.
pub fn weighted(rng: &mut Rng, weights: &[u64]) -> usize {
    let total: u64 = weights.iter().sum();
    let mut left = rng.below(total.max(1));
    for (index, weight) in weights.iter().enumerate() {
        if left < *weight {
            return index;
        }
        left -= weight;
    }
    0
}
