//! # shruti-cut
//!
//! Where to cut live sound into parts, the same everywhere it runs.
//!
//! - [`Detector`]: is this 20 ms frame a voice? Its level against a floor it learns from the
//!   quiet frames. Whole numbers only, so every machine gives the same answer.
//! - [`CutPolicy`]: when a part ends. Never before `min_part_ms`; at a long pause after that;
//!   past `soft_max_ms`, at a pause that shrinks from a breath to a gap between words by
//!   `hard_max_ms`; at `hard_max_ms` whatever is said.
//! - [`Cutter`]: takes samples in pieces of any size and gives each [`Cut`] as it falls, with
//!   whether a voice was heard in the part and why it ended. The same samples always give the
//!   same cuts, however they were split.
//!
//! A browser worker runs a port of this code; both are checked against the vectors in
//! `tests/vectors.json`.

#![forbid(unsafe_code)]

mod detector;
mod policy;

pub use detector::{Detector, DetectorSettings};
pub use policy::{CutPolicy, PolicyError};

/// Why a part ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CutWhy {
    /// A pause of `long_pause_ms` after `min_part_ms`.
    LongPause,
    /// A pause of `breath_ms` after `soft_max_ms`.
    Breath,
    /// `hard_max_ms` reached.
    HardMax,
    /// The sound ended (stop).
    End,
}

impl CutWhy {
    /// Its name, as in the vectors and the JavaScript port.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            CutWhy::LongPause => "longPause",
            CutWhy::Breath => "breath",
            CutWhy::HardMax => "hardMax",
            CutWhy::End => "end",
        }
    }
}

/// One part, cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    /// Its first sample, from the start of the sound.
    pub part_start: u64,
    /// Its length in samples.
    pub length: u64,
    /// A voice was heard in it (the protocol's `voiced`).
    pub voiced: bool,
    /// Why it ended.
    pub why: CutWhy,
}

/// Cuts sound into parts as it arrives.
#[derive(Clone, Debug)]
pub struct Cutter {
    policy: CutPolicy,
    detector: Detector,
    rate: u32,
    frame: usize,
    pending: Vec<i16>,
    part_start: u64,
    part_samples: u64,
    silence_samples: u64,
    voiced: bool,
}

impl Cutter {
    /// A cutter for sound at `rate` samples a second.
    ///
    /// # Errors
    ///
    /// The policy, detector settings or rate refused; see [`PolicyError`].
    pub fn new(
        policy: CutPolicy,
        detector: DetectorSettings,
        rate: u32,
    ) -> Result<Cutter, PolicyError> {
        policy.check()?;
        let detector = Detector::new(detector)?;
        if !(8_000..=192_000).contains(&rate) {
            return Err(PolicyError::SampleRate);
        }
        let frame = usize::try_from(rate.checked_div(50).unwrap_or(1).max(1)).unwrap_or(1);
        Ok(Cutter {
            policy,
            detector,
            rate,
            frame,
            pending: Vec::with_capacity(frame),
            part_start: 0,
            part_samples: 0,
            silence_samples: 0,
            voiced: false,
        })
    }

    /// Takes the next samples; gives the parts that ended in them, in order.
    pub fn push(&mut self, samples: &[i16]) -> Vec<Cut> {
        let mut cuts = Vec::new();
        let mut rest = samples;
        while !rest.is_empty() {
            let wanted = self.frame.saturating_sub(self.pending.len());
            let (take, after) = rest.split_at(wanted.min(rest.len()));
            self.pending.extend_from_slice(take);
            rest = after;
            if self.pending.len() == self.frame {
                if let Some(cut) = self.frame_done() {
                    cuts.push(cut);
                }
                self.pending.clear();
            }
        }
        cuts
    }

    /// The sound ended: the rest is the last part, if there is any.
    pub fn end(&mut self) -> Option<Cut> {
        let partial = u64::try_from(self.pending.len()).unwrap_or(0);
        if !self.pending.is_empty() && self.detector.hear(&self.pending) {
            self.voiced = true;
        }
        self.pending.clear();
        self.part_samples = self.part_samples.saturating_add(partial);
        if self.part_samples == 0 {
            return None;
        }
        Some(self.cut(CutWhy::End))
    }

    fn frame_done(&mut self) -> Option<Cut> {
        let voice = self.detector.hear(&self.pending);
        let frame = u64::try_from(self.frame).unwrap_or(0);
        self.part_samples = self.part_samples.saturating_add(frame);
        if voice {
            self.voiced = true;
            self.silence_samples = 0;
        } else {
            self.silence_samples = self.silence_samples.saturating_add(frame);
        }
        let part_ms = self.ms(self.part_samples);
        let pause_ms = self.ms(self.silence_samples);
        let policy = self.policy;
        let why = if part_ms >= policy.hard_max_ms {
            Some(CutWhy::HardMax)
        } else if part_ms >= policy.soft_max_ms && pause_ms >= policy.pause_needed(part_ms) {
            Some(CutWhy::Breath)
        } else if part_ms >= policy.min_part_ms && pause_ms >= policy.long_pause_ms {
            Some(CutWhy::LongPause)
        } else {
            None
        };
        why.map(|why| self.cut(why))
    }

    fn cut(&mut self, why: CutWhy) -> Cut {
        let cut = Cut {
            part_start: self.part_start,
            length: self.part_samples,
            voiced: self.voiced,
            why,
        };
        self.part_start = self.part_start.saturating_add(self.part_samples);
        self.part_samples = 0;
        self.silence_samples = 0;
        self.voiced = false;
        cut
    }

    fn ms(&self, samples: u64) -> u64 {
        samples
            .saturating_mul(1_000)
            .checked_div(u64::from(self.rate))
            .unwrap_or(0)
    }
}
