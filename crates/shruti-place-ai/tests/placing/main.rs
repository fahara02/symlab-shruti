//! The AI placers against the core: what the model is asked, what is made of its answer, and
//! that every proposal it leads to is one the core takes. `model` uses a model in process;
//! `http` uses the provider adapters against a fake server on this computer.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::wildcard_enum_match_arm,
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    missing_docs,
    unused_results,
    dead_code
)]

mod dictation;
#[cfg(all(feature = "anthropic", feature = "openai"))]
mod http;
mod model;
#[cfg(all(feature = "anthropic", feature = "openai"))]
mod server;
