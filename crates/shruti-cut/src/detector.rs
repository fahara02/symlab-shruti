//! Is a frame a voice? Its level against a floor learned from quiet frames.

use crate::policy::PolicyError;

/// How the detector tells a voice from the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetectorSettings {
    /// A frame is a voice when its level is at least this percent of the floor: 300 means three
    /// times the room's level.
    pub ratio_percent: u32,
    /// And at least this level (the mean of the samples' sizes), so a silent room's tiny floor
    /// does not make every breath a voice.
    pub level_min: u32,
}

impl Default for DetectorSettings {
    fn default() -> DetectorSettings {
        DetectorSettings {
            ratio_percent: 300,
            level_min: 300,
        }
    }
}

/// The speech detector. Its only state is the floor.
#[derive(Clone, Debug)]
pub struct Detector {
    settings: DetectorSettings,
    /// The room's level. It starts where the least level is the threshold, so a recording that
    /// begins with a voice is heard as one.
    floor: u32,
    /// The last frame's level.
    last: u32,
}

impl Detector {
    /// A detector with these settings.
    ///
    /// # Errors
    ///
    /// [`PolicyError::Ratio`] or [`PolicyError::LevelMin`] out of bounds.
    pub const fn new(settings: DetectorSettings) -> Result<Detector, PolicyError> {
        if settings.ratio_percent < 101 || settings.ratio_percent > 10_000 {
            return Err(PolicyError::Ratio);
        }
        if settings.level_min > 32_767 {
            return Err(PolicyError::LevelMin);
        }
        let floor = match settings
            .level_min
            .saturating_mul(100)
            .checked_div(settings.ratio_percent)
        {
            Some(floor) => floor,
            None => 0,
        };
        Ok(Detector {
            settings,
            floor,
            last: 0,
        })
    }

    /// Hears one frame: true when it is a voice. The floor follows a quieter frame at once and a
    /// louder quiet frame slowly (a 32nd of the way); during a voice it barely moves (a 4096th,
    /// about a tenth of the way over eight seconds), so a room that stays louder is learned within
    /// minutes and a long voice is never taken for the room.
    pub fn hear(&mut self, frame: &[i16]) -> bool {
        let level = level(frame);
        self.last = level;
        let floor = self.floor;
        let threshold = floor
            .saturating_mul(self.settings.ratio_percent)
            .checked_div(100)
            .unwrap_or(u32::MAX)
            .max(self.settings.level_min);
        let voice = level >= threshold;
        let rise = if voice { 4_096 } else { 32 };
        let next = if level < floor {
            level
        } else {
            floor.saturating_add(level.saturating_sub(floor).checked_div(rise).unwrap_or(0))
        };
        self.floor = next;
        voice
    }
}

impl Detector {
    /// The level of the last frame heard (the mean of its samples' sizes).
    #[must_use]
    pub const fn last_level(&self) -> u32 {
        self.last
    }
}

/// The mean of the samples' sizes; 0 for no sample.
fn level(frame: &[i16]) -> u32 {
    let sum = frame.iter().fold(0_u64, |sum, sample| {
        sum.saturating_add(u64::from(sample.unsigned_abs()))
    });
    let count = u64::try_from(frame.len()).unwrap_or(u64::MAX);
    u32::try_from(sum.checked_div(count).unwrap_or(0)).unwrap_or(u32::MAX)
}
