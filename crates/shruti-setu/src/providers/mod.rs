//! The services Setu speaks to, one module each.

pub mod deepgram;
pub mod openrouter;
pub mod scribe;
pub mod scribe_realtime;
pub mod soniox;

pub use deepgram::{DeepgramProvider, DeepgramSettings};
pub use openrouter::{OpenRouterProvider, OpenRouterSettings};
pub use scribe::{ScribeProvider, ScribeSettings};
