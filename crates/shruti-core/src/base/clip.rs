//! A clip of sound handed to a recogniser. Shared, never copied again; its `Debug` shows its
//! length only, so no sound reaches a log (guarantee 12).

use std::fmt;
use std::sync::Arc;

/// Mono 16-bit samples, shared between the core and the wish that carries them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Clip(Arc<[i16]>);

impl Clip {
    /// Wraps samples.
    #[must_use]
    pub fn new(samples: Arc<[i16]>) -> Clip {
        Clip(samples)
    }

    /// The samples.
    #[must_use]
    pub fn samples(&self) -> &[i16] {
        &self.0
    }

    /// The number of samples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True when the clip holds no sample.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Clip {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Clip({} samples)", self.0.len())
    }
}
