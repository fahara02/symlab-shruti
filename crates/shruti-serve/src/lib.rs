//! # shruti-serve
//!
//! The transports of a Symlab Shruti hub, and the `shruti-server` binary. Every transport is a
//! thin adapter around the transport-neutral [`shruti_server::Session`], so they all keep the
//! same contract (`shruti_server::contract`), and one listener serves them all:
//!
//! | Transport | Where | HTTP |
//! |---|---|---|
//! | gRPC, the `Hub` service of `proto/shruti/v1/shruti.proto` | `/shruti.v1.Hub/…` | HTTP/2 |
//! | WebSocket, JSON text and binary sound | `/v1/ws` | HTTP/1.1, HTTP/2 (CONNECT) |
//! | server-sent events and `POST` commands | `/v1/sessions…` | HTTP/1.1 or HTTP/2 |
//!
//! Each over plain TCP (h2c for HTTP/2) or TLS.
//!
//! - [`Link`]: a session for async code. The hub's calls can wait while a recogniser hears, so
//!   they run on the blocking pool; the session's `on_ready` wakes the writer, nothing polls.
//! - [`Access`]: names the caller from a bearer token or the peer's address ([`Identify`]) and
//!   decides what it may do (`shruti_server::Authorise`); nobody by default.
//! - [`router`]: every transport as one axum router, to serve with [`listen::serve`] or to merge
//!   into a host's own server. [`ticker::run`] ticks the hub's deadlines.
//! - [`Metrics`]: monitoring numbers without text or sound, as `GET /metrics` (Prometheus text,
//!   on the main listener for the role `metrics` only) or a [`MetricsSnapshot`] in process; it
//!   is the hub's `Observe`.
//! - The host and origin checks of a browser's requests (`allow-local`, WebSocket) are in the
//!   router.
//! - [`config`] and [`app`]: the binary's config file and the server it runs; [`drain`]: its
//!   graceful drain before a stop (`goAway`, `draining`).
//! - [`nadi`]: telemetry: the `traceparent` of each dictation, the browser's `stats`, the
//!   budgets as metrics on the same exposition, typed alerts and an optional OTLP export.
//! - [`speakers`]: speaker turns on parts and words with Kantha (`[kantha]`, cargo feature
//!   `kantha`), a `speakers` message after a part's phrase, never holding its commit.
//! - [`streamers`] and [`live_feed`]: streaming recognisers (`kind = "scribe-realtime"`,
//!   `"soniox"`) for the live pass, each open part heard as its sound arrives, apart from the
//!   record path.
//!
//! Another server hooks in either way: in process with `shruti_server::Hub` and `Session` (or a
//! [`Link`] in async code), or over any of the transports. See `docs/server.md`.
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

pub mod access;
pub mod admin;
pub mod app;
pub mod config;
#[doc(hidden)]
pub mod connection;
#[doc(hidden)]
pub mod demo;
pub mod device_lost;
pub mod drain;
#[doc(hidden)]
pub mod duplex;
pub mod exposition;
pub mod forward;
#[doc(hidden)]
pub mod grpc;
#[doc(hidden)]
pub mod guard;
#[doc(hidden)]
pub mod histogram;
pub mod hooks;
#[doc(hidden)]
pub mod http;
#[doc(hidden)]
pub mod json;
#[doc(hidden)]
pub mod json_recogniser;
pub mod link;
pub mod listen;
pub mod live_feed;
#[doc(hidden)]
pub mod log;
pub mod marks;
pub mod metrics;
pub mod nadi;
#[doc(hidden)]
pub mod notes;
#[doc(hidden)]
pub mod pages;
#[doc(hidden)]
pub mod placers;
mod poll;
#[doc(hidden)]
pub mod profiles;
pub mod proto;
pub mod providers;
#[doc(hidden)]
pub mod pump;
pub mod router;
/// Sankshep, the optional compressed sound path: off by default, gated.
pub mod sankshep;
pub mod served;
mod server_limits;
mod sessions;
pub mod setu;
pub mod speakers;
pub mod streamers;
pub mod ticker;
#[doc(hidden)]
pub mod worlds;
#[doc(hidden)]
pub mod ws;

pub use access::{Access, Credentials, Identify, LOCAL_PRINCIPAL};
pub use exposition::MetricsSnapshot;
pub use json::ClientFrame;
pub use link::{ConnectError, Link};
pub use metrics::Metrics;
pub use router::router;
pub use served::{Peer, ServeOptions, Served, ServedParts, TransportLimits, Who};
