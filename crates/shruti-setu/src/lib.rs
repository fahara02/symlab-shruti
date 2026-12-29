//! # shruti-setu
//!
//! Setu, the recogniser router: several recognition services behind one
//! `shruti_hear::Recognise`, so a Shruti hub uses them like one recogniser.
//!
//! - [`Provider`]: one service (batch HTTP, streaming socket, local sidecar), hearing one
//!   [`Clip`] and answering with Shruti's own types.
//! - The router (`router`): per-language order of providers, health scoring, hedged requests
//!   within the clip's budget, key-term limits per provider, and answers recorded to replay.
//! - Providers (`providers`): the services Setu speaks to.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod provider;
pub mod providers;

pub use provider::{Clip, Provider};
