//! A client's whole conversation with a hub, through the JSON protocol: each line is one text
//! message (or, after a `B`, one binary sound message), read and sent on a speaker's session,
//! with the clock moving and the hub ticking between them. Every message the hub sends back is
//! written as JSON. Nothing may panic, whatever the client sends.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_core::DurationMs;
use shruti_serve::json::{ClientFrame, read_binary_sound, read_client_frame, server_json};
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings};
use shruti_server::{Caller, ClientMessage, Hello, Role, Session};

/// Sends one line to the session.
fn send(session: &Session, line: &[u8]) {
    let message: Option<ClientMessage> = match line.split_first() {
        Some((b'B', sound)) => read_binary_sound(sound).ok(),
        _ => match std::str::from_utf8(line).ok().map(read_client_frame) {
            Some(Ok(ClientFrame::Command(message))) => Some(message),
            _ => None,
        },
    };
    if let Some(message) = message {
        let _answer = session.send(message);
    }
}

fuzz_target!(|bytes: &[u8]| {
    let Ok(fixture) = Fixture::new(hub_settings()) else {
        return;
    };
    fixture.access.allow("fuzz", Role::Speaker);
    let caller = Caller::new("fuzz");
    let hello = Hello::Open {
        profile: PROFILE.to_owned(),
        role: Role::Speaker,
    };
    let Ok(session) = fixture.hub.connect(&caller, &hello) else {
        return;
    };
    for line in bytes.split(|byte| *byte == b'\n').take(256) {
        send(&session, line);
        fixture.clock.advance(DurationMs(250));
        fixture.hub.tick();
        for message in session.pull_all() {
            let _shown = server_json(&message);
        }
    }
    session.leave();
});
