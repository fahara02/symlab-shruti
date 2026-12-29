//! # shruti-setu
//!
//! Setu, the recogniser router: several recognition services behind one
//! `shruti_hear::Recognise`, so a Shruti hub uses them like one recogniser.
//!
//! - [`Provider`]: one service (batch HTTP, streaming socket, local sidecar), hearing one
//!   clip through Shruti's own `Recognise`.
//! - The router (`router`): per-language order of providers, health scoring, hedged requests
//!   within the clip's budget, key-term limits per provider, and answers recorded to replay.
//! - Providers (`providers`): the services Setu speaks to.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod named;
mod provider;
pub mod providers;
mod router;
mod spend;

pub use named::Named;
pub use provider::Provider;
pub use router::{
    Answered, BUDGET_MIN_MS, COOL_DOWN_DEFAULT_MS, Health, OPEN_AFTER_DEFAULT, Router, RouterError,
    RouterSettings,
};
pub use spend::{SpendBook, SpendLimits};
