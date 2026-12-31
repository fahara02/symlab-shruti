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
//! - [`Listen`]: a live pass fed with each part's sound as it arrives (a streaming recogniser),
//!   which the driver reads live words from; nothing of the record path waits on it.
//! - [`fakes`]: a scripted recogniser and placer for tests.
//! - `HttpRecogniser` (cargo feature `http`): a recogniser on a server that speaks the
//!   Whisper-style transcription interface, hosted or on the local network.
//! - `HttpJsonRecogniser` (cargo feature `http`): a recogniser on any server that takes a WAV
//!   file and answers JSON, set up rather than written (`HttpJsonSettings`).
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod clock;
#[cfg(feature = "contract")]
pub mod contract;
mod driver;
#[cfg(feature = "contract")]
pub mod fakes;
#[cfg(feature = "http")]
mod http;
mod listen;
mod place;
mod recognise;
mod retry_after;
mod turns;

pub use clock::{Clock, FakeClock, SystemClock};
pub use driver::{Driver, WISHES_PER_CALL_MAX, World};
#[cfg(feature = "http")]
pub use http::{
    ANSWER_BYTES_DEFAULT, ANSWER_BYTES_MAX, AnswerPaths, Body, CONNECT_TIMEOUT_DEFAULT_MS,
    CONNECT_TIMEOUT_MAX_MS, Field, HttpJsonRecogniser, HttpJsonSettings, HttpRecogniser,
    HttpSettings, HttpSetupError, PROMPT_CHARS_DEFAULT, PROMPT_CHARS_MAX, SOUND_BYTES_DEFAULT,
    SOUND_BYTES_MAX, Secret, Sent, TRANSCRIPTIONS_PATH, TraceSource, WORD_LIST_DEFAULT,
    WORD_LIST_MAX,
};
pub use listen::{Listen, LiveSound};
pub use place::{Place, RulePlace};
pub use recognise::{
    Compressed, HearFailure, HearUnvoiced, Heard, HeardTimed, Recognise, Request, SoundFormat,
    refuse_empty,
};
pub use turns::{
    Diarized, SpeakerTurn, TURN_LABEL_BYTES_MAX, label_fits, turns_fit, turns_of_labels,
};
