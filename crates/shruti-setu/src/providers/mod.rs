//! The services Setu speaks to, one module each.

pub mod deepgram;
pub use deepgram::{DeepgramProvider, DeepgramSettings};
