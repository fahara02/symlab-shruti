//! The services Setu speaks to, one module each.

pub mod deepgram;
pub mod scribe;

pub use deepgram::{DeepgramProvider, DeepgramSettings};
pub use scribe::{ScribeProvider, ScribeSettings};
