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
//! - Streaming, for the live pass (`stream`, `feed`): a [`Streamer`] opens [`LiveStream`]s
//!   whose pushes never wait on the network; a [`LiveFeed`] keeps one open, apart from the
//!   router, so nothing of the record path waits on the live pass.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

mod failure;
mod feed;
mod named;
mod provider;
pub mod providers;
mod router;
mod socket;
mod spend;
mod stream;

pub use feed::{BACKOFF_MAX_DEFAULT_MS, BACKOFF_MIN_DEFAULT_MS, FeedSettings, FeedStats, LiveFeed};
pub use named::Named;
pub use provider::Provider;
pub use router::{
    AUTH_COOL_DOWN_DEFAULT_MS, Answered, BUDGET_MIN_MS, COOL_DOWN_DEFAULT_MS, Health,
    OPEN_AFTER_DEFAULT, QUOTA_WAIT_MAX_MS, Router, RouterError, RouterSettings,
};
pub use socket::{STREAM_CONNECT_DEFAULT_MS, STREAM_QUEUE_DEFAULT, StreamSetupError};
pub use spend::{SpendBook, SpendLimits};
pub use stream::{LiveStream, LiveText, LiveWords, Streamer};
