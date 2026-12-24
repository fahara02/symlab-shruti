//! Units. Every quantity the core counts is a type of its own, so a sample offset cannot be
//! passed where milliseconds are meant. Arithmetic saturates or is checked; none can overflow.

/// A moment on the host's clock, in milliseconds. The core never reads a clock: every command
/// brings its moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeMs(pub u64);

/// A length of time in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DurationMs(pub u64);

impl TimeMs {
    /// This moment plus a duration; the end of time when it would overflow.
    #[must_use]
    pub const fn after(self, duration: DurationMs) -> TimeMs {
        TimeMs(self.0.saturating_add(duration.0))
    }

    /// True once this moment has come at `now`.
    #[must_use]
    pub const fn has_come(self, now: TimeMs) -> bool {
        now.0 >= self.0
    }
}

/// A position on a dictation's sound clock, in samples from its first sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleOffset(pub u64);

/// A number of samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Samples(pub u64);

impl SampleOffset {
    /// This offset moved on by `count` samples; `None` when it would overflow.
    #[must_use]
    pub const fn plus(self, count: Samples) -> Option<SampleOffset> {
        match self.0.checked_add(count.0) {
            Some(value) => Some(SampleOffset(value)),
            None => None,
        }
    }

    /// Samples from `earlier` to this offset; zero when `earlier` lies after it.
    #[must_use]
    pub const fn since(self, earlier: SampleOffset) -> Samples {
        Samples(self.0.saturating_sub(earlier.0))
    }
}

impl Samples {
    /// The sum, saturating.
    #[must_use]
    pub const fn plus(self, other: Samples) -> Samples {
        Samples(self.0.saturating_add(other.0))
    }

    /// The difference; zero when `other` is larger.
    #[must_use]
    pub const fn minus(self, other: Samples) -> Samples {
        Samples(self.0.saturating_sub(other.0))
    }
}

/// Samples per second of a dictation's sound. Checked to be positive when settings are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleRate(pub u32);

impl SampleRate {
    /// The number of samples in `duration`, rounded down.
    #[must_use]
    pub fn samples_in(self, duration: DurationMs) -> Samples {
        let per_ms_scaled = duration.0.saturating_mul(u64::from(self.0));
        Samples(per_ms_scaled / MS_PER_SECOND)
    }

    /// The duration of `count` samples, rounded down; zero for a rate of zero.
    #[must_use]
    pub fn duration_of(self, count: Samples) -> DurationMs {
        let scaled = count.0.saturating_mul(MS_PER_SECOND);
        match scaled.checked_div(u64::from(self.0)) {
            Some(value) => DurationMs(value),
            None => DurationMs(0),
        }
    }
}

/// Milliseconds in a second: a fact, not a setting.
const MS_PER_SECOND: u64 = 1000;

/// A part of a dictation, numbered by the client from 0 in the order spoken. Numbers go on
/// after a reconnect; they never start again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartNo(pub u32);

impl PartNo {
    /// The next part number, saturating.
    #[must_use]
    pub const fn next(self) -> PartNo {
        PartNo(self.0.saturating_add(1))
    }
}

/// The number of an event, from 1, without holes, in one dictation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Seq(pub u64);

/// A counter that changes with each change of its kind (placement, owner).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(pub u64);

impl Revision {
    /// The next revision, saturating.
    #[must_use]
    pub const fn next(self) -> Revision {
        Revision(self.0.saturating_add(1))
    }
}

/// How many times a dictation was rebuilt from its events. Part of every wish id, so an answer to
/// a wish made before a crash is never taken for a new one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Epoch(pub u32);

/// The id of a wish: the epoch and a counter inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WishId {
    /// The rebuild the wish was made in.
    pub epoch: Epoch,
    /// The counter within that epoch, from 1.
    pub number: u64,
}

/// The id of an item of placed text, made by the core from a counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub u64);

/// The id of a question, made by the core from a counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuestionId(pub u32);

/// The number of an amendment: text that replaced heard words after a question was answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AmendmentNo(pub u32);

/// The position of a recogniser in the checked settings' order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecogniserNo(pub u16);

/// Thousandths, from 0 to 1000. Decisions use whole numbers, never floating point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Permille(u16);

/// The most a permille can hold.
const PERMILLE_MAX: u16 = 1000;

impl Permille {
    /// A permille, or `None` above 1000.
    #[must_use]
    pub const fn new(value: u16) -> Option<Permille> {
        if value > PERMILLE_MAX {
            return None;
        }
        Some(Permille(value))
    }

    /// The value in thousandths.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }

    /// True when `part` out of `whole` is more than this share. A whole of 0 is never more.
    #[must_use]
    pub fn is_exceeded_by(self, part: u64, whole: u64) -> bool {
        let scaled_part = part.saturating_mul(u64::from(PERMILLE_MAX));
        let scaled_whole = whole.saturating_mul(u64::from(self.0));
        whole > 0 && scaled_part > scaled_whole
    }
}
