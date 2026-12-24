//! A tiny HTTP server on this computer, started by a test: it reads each request whole, keeps a
//! copy, and answers as the test's rule says. One connection at a time, closed after each answer.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// One request as it came.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// `POST /path HTTP/1.1`.
    pub line: String,
    /// Header lines, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Seen {
    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body as JSON.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// How to answer one request.
pub enum Reply {
    /// A status and a body.
    Json(u16, String),
    /// Wait, then answer.
    Slow(Duration, u16, String),
    /// Success with a body of this many bytes.
    Huge(usize),
}

/// A running server.
pub struct Server {
    /// `http://127.0.0.1:<port>`.
    pub address: String,
    /// Every request seen.
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    /// Starts a server that answers each request by `rule`.
    pub fn start(rule: impl Fn(&Seen) -> Reply + Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ignored = serve(stream, &rule, &kept);
            }
        });
        Server { address, seen }
    }

    /// The requests seen so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// An address where nothing listens.
pub fn nobody() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    address
}

fn serve(
    stream: TcpStream,
    rule: &impl Fn(&Seen) -> Reply,
    kept: &Mutex<Vec<Seen>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let seen = read_request(&mut reader)?;
    let reply = rule(&seen);
    kept.lock().unwrap().push(seen);
    match reply {
        Reply::Json(status, body) => answer(&mut writer, status, body.as_bytes()),
        Reply::Slow(wait, status, body) => {
            thread::sleep(wait);
            answer(&mut writer, status, body.as_bytes())
        }
        Reply::Huge(bytes) => answer(&mut writer, 200, &vec![b' '; bytes]),
    }
}

fn read_request(reader: &mut impl BufRead) -> std::io::Result<Seen> {
    let mut seen = Seen::default();
    reader.read_line(&mut seen.line)?;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            seen.headers
                .push((name.trim().to_lowercase(), value.trim().to_owned()));
        }
    }
    let length: usize = seen
        .header("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    seen.body = vec![0; length];
    reader.read_exact(&mut seen.body)?;
    Ok(seen)
}

fn answer(writer: &mut impl Write, status: u16, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    writer.write_all(head.as_bytes())?;
    writer.write_all(body)?;
    writer.flush()
}
