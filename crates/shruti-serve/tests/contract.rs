//! The contract suite of `shruti_server` against every transport, through real sockets on
//! 127.0.0.1: gRPC over HTTP/2 (h2c and TLS); WebSocket over HTTP/1.1 (plain and TLS) and over
//! HTTP/2 (extended CONNECT); server-sent events with HTTP commands over HTTP/1.1 and HTTP/2
//! (plain and TLS). None may behave differently from the hub in process.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm
)]

mod harness;

use harness::client::{Kind, Over};
use harness::net::Version;
use shruti_server::contract::check;

fn keeps_the_contract(kind: Kind, version: Version, tls: bool) {
    let mut transport = Over::new(kind, version, tls);
    assert_eq!(
        check(&mut transport),
        Ok(()),
        "{kind:?} over {version:?}, TLS {tls}"
    );
}

// covers: REQ-SERVE-001
#[test]
fn grpc_over_h2c_keeps_the_contract() {
    keeps_the_contract(Kind::Grpc, Version::Two, false);
}

// covers: REQ-SERVE-001, REQ-SERVE-004
#[test]
fn grpc_over_tls_keeps_the_contract() {
    keeps_the_contract(Kind::Grpc, Version::Two, true);
}

// covers: REQ-SERVE-001
#[test]
fn websocket_over_http1_keeps_the_contract() {
    keeps_the_contract(Kind::Ws, Version::One, false);
}

// covers: REQ-SERVE-001, REQ-SERVE-004
#[test]
fn websocket_over_http2_keeps_the_contract() {
    keeps_the_contract(Kind::Ws, Version::Two, false);
}

// covers: REQ-SERVE-001, REQ-SERVE-004
#[test]
fn websocket_over_tls_keeps_the_contract() {
    keeps_the_contract(Kind::Ws, Version::One, true);
}

// covers: REQ-SERVE-001
#[test]
fn server_sent_events_over_http1_keep_the_contract() {
    keeps_the_contract(Kind::Sse, Version::One, false);
}

// covers: REQ-SERVE-001, REQ-SERVE-004
#[test]
fn server_sent_events_over_http2_keep_the_contract() {
    keeps_the_contract(Kind::Sse, Version::Two, false);
}

// covers: REQ-SERVE-001, REQ-SERVE-004
#[test]
fn server_sent_events_over_tls_keep_the_contract() {
    keeps_the_contract(Kind::Sse, Version::Two, true);
}

// covers: REQ-SERVE-010
#[test]
fn long_polling_over_http1_keeps_the_contract() {
    keeps_the_contract(Kind::Poll, Version::One, false);
}

// covers: REQ-SERVE-010
#[test]
fn long_polling_over_http2_keeps_the_contract() {
    keeps_the_contract(Kind::Poll, Version::Two, false);
}
