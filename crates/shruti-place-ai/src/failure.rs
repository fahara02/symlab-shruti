//! Why a model gave no usable placement. Each failure is typed, names no heard word and no key,
//! and maps onto the core's `WishFailed`, so the core asks again or leaves the words not placed.

use std::fmt;

use shruti_core::WishFailed;

/// Why asking a model for a placement failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AiFailure {
    /// The provider refused the request, or the model declined to answer.
    Refused,
    /// The provider is out of reach: no connection, a key or address not taken, too busy.
    Unavailable,
    /// The budget ran out before a whole answer came.
    TimedOut,
    /// The answer is not what was asked for: not JSON, not the schema, cut short, or longer
    /// than the bounded read.
    Broken,
    /// Anything else that went wrong.
    Error,
}

impl AiFailure {
    /// The failure as the core counts it.
    #[must_use]
    pub const fn wish_failed(self) -> WishFailed {
        match self {
            AiFailure::Refused => WishFailed::Refused,
            AiFailure::Unavailable => WishFailed::Unavailable,
            AiFailure::TimedOut | AiFailure::Broken | AiFailure::Error => WishFailed::Error,
        }
    }

    /// A short name, for counting and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            AiFailure::Refused => "refused",
            AiFailure::Unavailable => "unavailable",
            AiFailure::TimedOut => "timed out",
            AiFailure::Broken => "broken answer",
            AiFailure::Error => "error",
        }
    }
}

impl fmt::Display for AiFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for AiFailure {}
