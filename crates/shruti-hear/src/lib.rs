//! # shruti-hear
//!
//! What a recogniser is, and the host's side of a dictation done for it.
//!
//! - [`Recognise`]: hear one clip in a language with a word list, within a budget; text and an
//!   optional confidence, or a typed [`HearFailure`]. Its contract is on the trait, and
//!   [`contract::check`] proves it for any implementation.
//! - [`Clock`]: the moment now. [`SystemClock`] for hosts, [`FakeClock`] for tests.
//! - [`Place`]: propose where the words go; [`RulePlace`] adapts `shruti_place::RulePlacer`.
//! - [`Driver`]: owns a `shruti_core::Dictation`, gives each command the clock's moment, does
//!   its wishes with the recognisers named in the settings, the live reader and the placer, and
//!   ticks when a deadline falls due.
//! - [`fakes`]: a scripted recogniser and placer for tests.
//! - `HttpRecogniser` (cargo feature `http`): a recogniser on a server that speaks the
//!   Whisper-style transcription interface, hosted or on the local network.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod clock;
pub mod contract;
mod driver;
pub mod fakes;
#[cfg(feature = "http")]
mod http;
mod place;
mod recognise;

pub use clock::{Clock, FakeClock, SystemClock};
pub use driver::{Driver, WISHES_PER_CALL_MAX, World};
#[cfg(feature = "http")]
pub use http::{
    ANSWER_BYTES_DEFAULT, CONNECT_TIMEOUT_DEFAULT_MS, HttpRecogniser, HttpSettings, HttpSetupError,
    PROMPT_CHARS_DEFAULT, SOUND_BYTES_DEFAULT, Secret, TRANSCRIPTIONS_PATH,
};
pub use place::{Place, RulePlace};
pub use recognise::{HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty};
