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
}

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
        Ok(())
    }
}
