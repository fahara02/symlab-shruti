//! # shruti-cut
//!
//! Where to cut live sound into parts, the same everywhere it runs.
//!
//! - [`Detector`]: is this 20 ms frame a voice? Its level against a floor it learns from the
//!   quiet frames. Whole numbers only, so every machine gives the same answer.
//! - [`CutPolicy`]: when a part ends. Never before `min_part_ms`; at a long pause after that;
//!   past `soft_max_ms`, at a pause that shrinks from a breath to a gap between words by
//!   `hard_max_ms`; at `hard_max_ms` whatever is said, or with `look_back_ms` set at the end of
//!   the quietest frame shortly before it that ends at least `look_back_margin_ms` before it.
//! - [`VoicedRule`], the policy's `voiced_rule`: `"any"` (the default) calls a part voiced when
//!   any one frame was a voice and cuts silence like speech. `"share"` calls it voiced when it
//!   is speech-like ([`speech_like`]: at least one frame in twenty a voice) and merges silence:
//!   while the open part is not speech-like it is not cut at a pause; it grows until a voice
//!   starts, and is then cut `lead_in_ms` before the voice when at least `min_part_ms` of it
//!   lies before, or until `hard_max_ms`. Room noise and silence thus become few parts, each at
//!   most `hard_max_ms` and none voiced.
//! - [`Cutter`]: takes samples in pieces of any size and gives each [`Cut`] as it falls, with
//!   how many of its frames were a voice (under either rule), whether it is voiced, and why it
//!   ended. The same samples always give the same cuts, however they were split.
//!
//! A browser worker runs a port of this code; both are checked against the vectors in
//! `tests/vectors.json`.

#![forbid(unsafe_code)]

use std::collections::VecDeque;

mod detector;
mod policy;

pub use detector::{Detector, DetectorSettings};
pub use policy::{
    CutPolicy, LEAD_IN_MS_DEFAULT, LOOK_BACK_MARGIN_MS_DEFAULT, PolicyError, VoicedRule,
};

/// Why a part ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CutWhy {
    /// A pause of `long_pause_ms` after `min_part_ms`.
    LongPause,
    /// A pause of `breath_ms` after `soft_max_ms`.
    Breath,
    /// `hard_max_ms` reached.
    HardMax,
    /// Under [`VoicedRule::Share`], a part that was not speech-like when it was cut: before a
    /// voice that started after at least `min_part_ms` of it, or at `hard_max_ms`.
    Silence,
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
            CutWhy::Silence => "silence",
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
    /// It is voiced (the protocol's `voiced`) under the policy's [`VoicedRule`].
    pub voiced: bool,
    /// How many of its 20 ms frames the detector judged a voice.
    pub voiced_frames: u32,
    /// How many 20 ms frames it has; a shorter last frame at the end of the sound counts as one.
    pub frames: u32,
    /// Why it ended.
    pub why: CutWhy,
}

/// Whether a part is speech-like: at least one of its frames in twenty is a voice
/// (`voiced_frames * 20 >= frames`), the rule the hub uses for a near-silent clip. A short word
/// in a part of silence (300 ms in 1.5 s) is speech-like; a few loud frames of the room in
/// seconds of it are not.
#[must_use]
pub const fn speech_like(voiced_frames: u32, frames: u32) -> bool {
    voiced_frames.saturating_mul(20) >= frames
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
    /// The open part's frames, and how many of them were a voice.
    frames: u32,
    voiced_frames: u32,
    /// The last frames of the open part, as many as the look-back and the lead-in need: their
    /// level and whether each was a voice.
    recent: VecDeque<(u32, bool)>,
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
            frames: 0,
            voiced_frames: 0,
            recent: VecDeque::new(),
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

    /// The sound ended: the rest is the last part, if there is any. A shorter last frame counts
    /// as one frame.
    pub fn end(&mut self) -> Option<Cut> {
        if !self.pending.is_empty() {
            let voice = self.detector.hear(&self.pending);
            let partial = u64::try_from(self.pending.len()).unwrap_or(0);
            self.count(voice, partial);
        }
        self.pending.clear();
        if self.part_samples == 0 {
            return None;
        }
        Some(self.cut(CutWhy::End))
    }

    fn frame_done(&mut self) -> Option<Cut> {
        let voice = self.detector.hear(&self.pending);
        let was_silent = self.silent();
        self.remember(voice);
        self.count(voice, self.frame_samples());
        if voice && was_silent {
            if let Some(cut) = self.cut_at_onset() {
                return Some(cut);
            }
        }
        let part_ms = self.ms(self.part_samples);
        if self.silent() {
            return (part_ms >= self.policy.hard_max_ms).then(|| self.cut(CutWhy::Silence));
        }
        match self.rule(part_ms) {
            Some(CutWhy::HardMax) if self.policy.look_back_ms > 0 => Some(self.cut_back()),
            Some(why) => Some(self.cut(why)),
            None => None,
        }
    }

    /// The rule that ends a speech-like part this long, if one does.
    fn rule(&self, part_ms: u64) -> Option<CutWhy> {
        let pause_ms = self.ms(self.silence_samples);
        let policy = self.policy;
        if part_ms >= policy.hard_max_ms {
            Some(CutWhy::HardMax)
        } else if part_ms >= policy.soft_max_ms && pause_ms >= policy.pause_needed(part_ms) {
            Some(CutWhy::Breath)
        } else if part_ms >= policy.min_part_ms && pause_ms >= policy.long_pause_ms {
            Some(CutWhy::LongPause)
        } else {
            None
        }
    }

    /// Adds a frame of `samples` to the open part.
    fn count(&mut self, voice: bool, samples: u64) {
        self.part_samples = self.part_samples.saturating_add(samples);
        self.frames = self.frames.saturating_add(1);
        if voice {
            self.voiced_frames = self.voiced_frames.saturating_add(1);
            self.silence_samples = 0;
        } else {
            self.silence_samples = self.silence_samples.saturating_add(samples);
        }
    }

    /// Under [`VoicedRule::Share`], the open part has a frame and is not speech-like.
    const fn silent(&self) -> bool {
        matches!(self.policy.voiced_rule, VoicedRule::Share)
            && self.frames > 0
            && !speech_like(self.voiced_frames, self.frames)
    }

    /// Keeps the last frames the look-back and the lead-in need.
    fn remember(&mut self, voice: bool) {
        let kept = self
            .look_back_frames()
            .max(self.lead_in_frames().saturating_add(1));
        self.recent.push_back((self.detector.last_level(), voice));
        while self.recent.len() > kept {
            let _old = self.recent.pop_front();
        }
    }

    /// Under [`VoicedRule::Share`], a voice started in a part that was not speech-like: the part
    /// is cut `lead_in_ms` before
    /// the voice, when what is cut is at least `min_part_ms` long. The lead-in and the voice's
    /// frame begin the next part.
    fn cut_at_onset(&mut self) -> Option<Cut> {
        let carried = self
            .lead_in_frames()
            .saturating_add(1)
            .min(self.recent.len());
        let carried_samples = u64::try_from(carried)
            .unwrap_or(0)
            .saturating_mul(self.frame_samples());
        let kept = self.part_samples.saturating_sub(carried_samples);
        if self.ms(kept) < self.policy.min_part_ms {
            return None;
        }
        let skip = self.recent.len().saturating_sub(carried);
        let after = self.recent.iter().skip(skip).copied().collect();
        Some(self.cut_carrying(CutWhy::Silence, after))
    }

    /// A cut at the hard limit moved back to the end of the quietest recent frame that ends at
    /// least `look_back_margin_ms` before it: the frames after it begin the next part.
    fn cut_back(&mut self) -> Cut {
        let quietest = self.quietest();
        let after = self
            .recent
            .iter()
            .skip(quietest.saturating_add(1))
            .copied()
            .collect();
        self.cut_carrying(CutWhy::HardMax, after)
    }

    /// Cuts the open part without its last frames, `after`, which begin the next part.
    fn cut_carrying(&mut self, why: CutWhy, after: VecDeque<(u32, bool)>) -> Cut {
        let frame = self.frame_samples();
        let count = u32::try_from(after.len()).unwrap_or(u32::MAX);
        let voiced = u32::try_from(after.iter().filter(|(_level, voice)| *voice).count())
            .unwrap_or(u32::MAX);
        let carried = u64::from(count).saturating_mul(frame);
        self.part_samples = self.part_samples.saturating_sub(carried);
        self.frames = self.frames.saturating_sub(count);
        self.voiced_frames = self.voiced_frames.saturating_sub(voiced);
        let cut = self.cut(why);
        self.part_samples = carried;
        self.frames = count;
        self.voiced_frames = voiced;
        let quiet_tail = after
            .iter()
            .rev()
            .take_while(|(_level, voice)| !*voice)
            .count();
        self.silence_samples = u64::try_from(quiet_tail).unwrap_or(0).saturating_mul(frame);
        self.recent = after;
        cut
    }

    /// The index in `recent` of the quietest frame of the look-back, the earliest of equals,
    /// among those that end at least `look_back_margin_ms` before the hard limit (the end of the
    /// last); among all of the look-back when the margin leaves none.
    fn quietest(&self) -> usize {
        let count = self.recent.len();
        let start = count.saturating_sub(self.look_back_frames());
        let window = count.saturating_sub(start);
        let margin = self.policy.look_back_margin_ms.div_ceil(20);
        let excluded = usize::try_from(margin).unwrap_or(usize::MAX);
        let searched = match window.checked_sub(excluded) {
            Some(left) if left > 0 => left,
            _ => window,
        };
        self.recent
            .iter()
            .enumerate()
            .skip(start)
            .take(searched)
            .min_by_key(|(index, (level, _voice))| (*level, *index))
            .map_or(start, |(index, _)| index)
    }

    fn cut(&mut self, why: CutWhy) -> Cut {
        let cut = Cut {
            part_start: self.part_start,
            length: self.part_samples,
            voiced: self
                .policy
                .voiced_rule
                .voiced(self.voiced_frames, self.frames),
            voiced_frames: self.voiced_frames,
            frames: self.frames,
            why,
        };
        self.part_start = self.part_start.saturating_add(self.part_samples);
        self.part_samples = 0;
        self.silence_samples = 0;
        self.frames = 0;
        self.voiced_frames = 0;
        self.recent.clear();
        cut
    }

    /// The frames of the look-back.
    fn look_back_frames(&self) -> usize {
        usize::try_from(self.policy.look_back_ms.checked_div(20).unwrap_or(0)).unwrap_or(0)
    }

    /// The whole frames of the lead-in.
    fn lead_in_frames(&self) -> usize {
        usize::try_from(self.policy.lead_in_ms.checked_div(20).unwrap_or(0)).unwrap_or(0)
    }

    fn frame_samples(&self) -> u64 {
        u64::try_from(self.frame).unwrap_or(0)
    }

    fn ms(&self, samples: u64) -> u64 {
        samples
            .saturating_mul(1_000)
            .checked_div(u64::from(self.rate))
            .unwrap_or(0)
    }
}
