//! # shruti-place-ai
//!
//! Ready-made placers that ask a language model where heard words belong. The model can only
//! choose words, never write them: each value names heard words by their numbers in the
//! question, the proposal's spans are built from those numbers, and a value whose numbers or
//! copied text do not fit the heard words is dropped and counted. The proposal is spans of heard
//! words, and the core checks it as a whole.
//!
//! - [`AiPlacer`]: builds the [`Question`] (fields, how they are said, the cursor, the heard
//!   words numbered in spoken order, a JSON schema), asks a [`Model`], reads the answer strictly
//!   and builds the proposal from the word numbers. It is a `shruti_hear::Place`, so the driver
//!   can use it.
//! - [`Fallback`]: one placer, and another when it fails; usually the AI placer, then
//!   `shruti_hear::RulePlace`.
//! - [`AiFailure`]: why there was no usable answer, mapped onto the core's `WishFailed`.
//! - `AnthropicModel` (cargo feature `anthropic`): Claude through the Messages API, with
//!   structured output.
//! - `OpenAiModel` (cargo feature `openai`): any OpenAI-compatible chat completions server,
//!   hosted or local, with structured output or JSON mode.
//!
//! **Heard text leaves the computer.** A model on a provider receives the dictation's words in
//! every request. A host uses these placers only where its text may go to that provider; keys
//! come from the host, never from the environment.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod answer;
mod choose;
mod failure;
mod fallback;
#[cfg(any(feature = "anthropic", feature = "openai"))]
mod http;
mod placer;
mod question;

pub use failure::AiFailure;
pub use fallback::Fallback;
#[cfg(feature = "anthropic")]
pub use http::anthropic::{
    ANTHROPIC_ADDRESS, ANTHROPIC_MAX_TOKENS_DEFAULT, ANTHROPIC_MODEL_DEFAULT, ANTHROPIC_PATH,
    ANTHROPIC_VERSION, AnthropicModel,
};
#[cfg(feature = "openai")]
pub use http::openai::{AnswerFormat, CHAT_COMPLETIONS_PATH, OpenAiModel};
#[cfg(any(feature = "anthropic", feature = "openai"))]
pub use http::settings::{
    ANSWER_BYTES_DEFAULT, ANSWER_BYTES_MAX, CONNECT_TIMEOUT_DEFAULT_MS, CONNECT_TIMEOUT_MAX_MS,
    MAX_TOKENS_MAX, ModelSettings, Secret, SetupError,
};
pub use placer::{AI_BUDGET_DEFAULT_MS, AiPlacer, Model, Report};
pub use question::{ModelQuestion, SCHEMA_NAME};
