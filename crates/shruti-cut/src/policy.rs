//! When a part ends, and the bounds on it.

use std::fmt;

/// When a part ends. Milliseconds of sound, not of the clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutPolicy {
    /// No part ends before this (except at the end of the sound).
    pub min_part_ms: u64,
    /// Past `soft_max_ms`, a pause this long ends the part.
    pub breath_ms: u64,
    /// Past `min_part_ms`, a pause this long ends the part.
    pub long_pause_ms: u64,
    /// Past this, the next breath ends the part.
    pub soft_max_ms: u64,
    /// The part ends here, whatever is said.
    pub hard_max_ms: u64,
    /// Past `soft_max_ms` the pause that ends a part shrinks steadily from `breath_ms` to this at
    /// `hard_max_ms`, so a part ends at a gap between words rather than at the hard limit.
    pub gap_ms: u64,
    /// A part cut at `hard_max_ms` is cut instead at the end of the quietest 20 ms frame within
    /// this much before it (the earliest of equals) that ends at least `look_back_margin_ms`
    /// before it; the frames after that frame begin the next part. 0: cut at `hard_max_ms`.
    /// The sound of the last `look_back_ms` must not be sent before the cut is known.
    pub look_back_ms: u64,
    /// The look-back passes over the frames that end less than this before `hard_max_ms`, so a
    /// quiet last frame does not leave the cut at the hard limit. When it leaves no frame (it is
    /// at least `look_back_ms`), every frame of the look-back is searched, as with 0.
    /// [`LOOK_BACK_MARGIN_MS_DEFAULT`] unless a host has reason to change it.
    pub look_back_margin_ms: u64,
    /// When a part is voiced, and whether silence is merged; see [`VoicedRule`].
    pub voiced_rule: VoicedRule,
    /// Under [`VoicedRule::Share`]: when a voice starts after at least `min_part_ms` of a part
    /// that is not speech-like, the part is cut this much (in whole 20 ms frames) before the
    /// voice's first frame, so the speech part begins slightly before the voice. Unused under
    /// [`VoicedRule::Any`]. [`LEAD_IN_MS_DEFAULT`] unless a host has reason to change it; at most
    /// 500, and at most `min_part_ms - 20`.
    pub lead_in_ms: u64,
}

/// When a cut is `voiced`, and whether silence is merged. Every cut gives its `voiced_frames`
/// and `frames` under either rule, so a host can measure before it switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VoicedRule {
    /// `"any"`, the default: voiced when any one frame was a voice, and silence is cut like
    /// speech (at `long_pause_ms` once past `min_part_ms`).
    #[default]
    Any,
    /// `"share"`: voiced when speech-like ([`crate::speech_like`]: at least one frame in twenty
    /// a voice), and silence is merged: while the open part is not speech-like it is not cut at
    /// a pause, but grows until a voice starts or until `hard_max_ms`.
    Share,
}

impl VoicedRule {
    /// Its name, as in the vectors and the JavaScript port's `voicedRule`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            VoicedRule::Any => "any",
            VoicedRule::Share => "share",
        }
    }

    /// Whether a part with these counts is voiced under this rule.
    #[must_use]
    pub const fn voiced(self, voiced_frames: u32, frames: u32) -> bool {
        match self {
            VoicedRule::Any => voiced_frames > 0,
            VoicedRule::Share => crate::speech_like(voiced_frames, frames),
        }
    }
}

/// The usual `lead_in_ms`: five 20 ms frames.
pub const LEAD_IN_MS_DEFAULT: u64 = 100;

/// The usual `look_back_margin_ms`: three 20 ms frames.
pub const LOOK_BACK_MARGIN_MS_DEFAULT: u64 = 60;

/// The longest part any policy may allow.
pub const HARD_MAX_LIMIT_MS: u64 = 120_000;

/// Why a policy, detector settings or rate was refused. Each names what to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PolicyError {
    /// `min_part_ms` under 200.
    MinPart,
    /// `breath_ms` under 100.
    Breath,
    /// `long_pause_ms` shorter than `breath_ms`.
    LongPause,
    /// `soft_max_ms` under `min_part_ms`.
    SoftMax,
    /// `hard_max_ms` under `soft_max_ms`, or over [`HARD_MAX_LIMIT_MS`].
    HardMax,
    /// `gap_ms` under 40, or over `breath_ms`.
    Gap,
    /// `look_back_ms` over 1000, or over `hard_max_ms - min_part_ms`.
    LookBack,
    /// `look_back_margin_ms` over 1000.
    LookBackMargin,
    /// `lead_in_ms` over 500, or over `min_part_ms - 20`.
    LeadIn,
    /// The detector's ratio is under 101 percent or over 10,000.
    Ratio,
    /// The detector's least level is over 32,767.
    LevelMin,
    /// The sample rate is outside 8,000 to 192,000.
    SampleRate,
}

impl PolicyError {
    /// The field's name in the JavaScript settings, for messages.
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            PolicyError::MinPart => "minPartMs",
            PolicyError::Breath => "breathMs",
            PolicyError::LongPause => "longPauseMs",
            PolicyError::SoftMax => "softMaxMs",
            PolicyError::HardMax => "hardMaxMs",
            PolicyError::Gap => "gapMs",
            PolicyError::LookBack => "lookBackMs",
            PolicyError::LookBackMargin => "lookBackMarginMs",
            PolicyError::LeadIn => "leadInMs",
            PolicyError::Ratio => "ratioPercent",
            PolicyError::LevelMin => "levelMin",
            PolicyError::SampleRate => "sampleRate",
        }
    }
}

impl fmt::Display for PolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} out of bounds", self.field())
    }
}

impl std::error::Error for PolicyError {}

impl CutPolicy {
    /// Checks the policy's bounds and order.
    ///
    /// # Errors
    ///
    /// The first value out of bounds.
    pub const fn check(&self) -> Result<(), PolicyError> {
        if self.min_part_ms < 200 {
            return Err(PolicyError::MinPart);
        }
        if self.breath_ms < 100 {
            return Err(PolicyError::Breath);
        }
        if self.long_pause_ms < self.breath_ms {
            return Err(PolicyError::LongPause);
        }
        if self.soft_max_ms < self.min_part_ms {
            return Err(PolicyError::SoftMax);
        }
        if self.hard_max_ms < self.soft_max_ms || self.hard_max_ms > HARD_MAX_LIMIT_MS {
            return Err(PolicyError::HardMax);
        }
        if self.gap_ms < 40 || self.gap_ms > self.breath_ms {
            return Err(PolicyError::Gap);
        }
        if self.look_back_ms > 1_000
            || self.look_back_ms > self.hard_max_ms.saturating_sub(self.min_part_ms)
        {
            return Err(PolicyError::LookBack);
        }
        if self.look_back_margin_ms > 1_000 {
            return Err(PolicyError::LookBackMargin);
        }
        if self.lead_in_ms > 500 || self.lead_in_ms > self.min_part_ms.saturating_sub(20) {
            return Err(PolicyError::LeadIn);
        }
        Ok(())
    }

    /// The pause that ends a part this long, past `soft_max_ms`: from `breath_ms` down to
    /// `gap_ms` at `hard_max_ms`, in whole milliseconds.
    #[must_use]
    pub const fn pause_needed(&self, part_ms: u64) -> u64 {
        let span = self.hard_max_ms.saturating_sub(self.soft_max_ms);
        let past = part_ms.saturating_sub(self.soft_max_ms);
        let drop = self.breath_ms.saturating_sub(self.gap_ms);
        let shrink = match drop.saturating_mul(past).checked_div(span) {
            Some(shrink) => shrink,
            None => drop,
        };
        self.breath_ms.saturating_sub(shrink)
    }
}
