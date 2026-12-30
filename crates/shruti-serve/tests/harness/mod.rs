//! What the transport tests share: a test server on 127.0.0.1, clients for every transport over
//! HTTP/1.1 and HTTP/2 (plain and TLS), and decoders from the wire back to the hub's messages, so
//! the contract suite of `shruti_server` runs through real sockets.

#![allow(
    dead_code,
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm
)]

pub mod client;
pub mod decode;
pub mod encode;
pub mod grpc;
pub mod net;
pub mod process;
pub mod raw;
pub mod server;
pub mod sse;
pub mod ws;
