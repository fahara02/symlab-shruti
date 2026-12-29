//! A fake streaming service: a WebSocket server on this computer that notes what it was sent
//! and answers as a test's script says.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::wildcard_enum_match_arm,
    clippy::let_underscore_must_use,
    clippy::cognitive_complexity,
    missing_docs,
    unused_results,
    dead_code
)]

use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket};

/// What the server was sent.
#[derive(Debug, Default)]
pub struct Seen {
    pub connections: usize,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub texts: Vec<String>,
    pub audio_bytes: usize,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    }
}

pub type Shared = Arc<Mutex<Seen>>;
pub type Script = fn(&mut WebSocket<TcpStream>, &Shared, usize);

/// A server answering `connections` connections, each by `script` (given its number from 0).
pub fn serve(connections: usize, script: Script) -> (String, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://{}/listen", listener.local_addr().unwrap());
    let seen: Shared = Arc::default();
    let noted = Arc::clone(&seen);
    std::thread::spawn(move || {
        for number in 0..connections {
            let (tcp, _) = listener.accept().unwrap();
            let noted = Arc::clone(&noted);
            std::thread::spawn(move || answer(tcp, &noted, number, script));
        }
    });
    (address, seen)
}

/// A server that takes a connection and says nothing for `ms`, not even the handshake.
pub fn serve_stalled(ms: u64) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://{}/listen", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (_tcp, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_millis(ms));
    });
    address
}

fn answer(tcp: TcpStream, seen: &Shared, number: usize, script: Script) {
    let noted = Arc::clone(seen);
    let callback = move |request: &Request, response: Response| {
        let mut seen = noted.lock().unwrap();
        seen.connections += 1;
        seen.query = request.uri().query().unwrap_or("").to_owned();
        seen.headers = request
            .headers()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap_or("").to_owned()))
            .collect();
        Ok(response)
    };
    let Ok(mut socket) = tungstenite::accept_hdr(tcp, callback) else {
        return;
    };
    script(&mut socket, seen, number);
}

/// The next message, noted; `None` once the client is gone.
pub fn next(socket: &mut WebSocket<TcpStream>, seen: &Shared) -> Option<Message> {
    let message = socket.read().ok()?;
    let mut seen = seen.lock().unwrap();
    match &message {
        Message::Text(text) => seen.texts.push(text.as_str().to_owned()),
        Message::Binary(bytes) => seen.audio_bytes += bytes.len(),
        _ => {}
    }
    Some(message)
}

/// Sends a text message.
pub fn say(socket: &mut WebSocket<TcpStream>, text: &str) {
    let _ = socket.send(Message::text(text.to_owned()));
}

/// Reads until the client is gone.
pub fn drain(socket: &mut WebSocket<TcpStream>, seen: &Shared) {
    while next(socket, seen).is_some() {}
}

/// Waits up to `ms` for `done` to hold, checking every few milliseconds.
pub fn eventually(ms: u64, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}
