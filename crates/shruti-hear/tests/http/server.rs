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

    /// A text field of the multipart body.
    pub fn field(&self, name: &str) -> Option<String> {
        let text = String::from_utf8_lossy(&self.body);
        let marker = format!("name=\"{name}\"\r\n\r\n");
        let start = text.find(&marker)? + marker.len();
        let end = text[start..].find("\r\n")? + start;
        Some(text[start..end].to_owned())
    }

    /// The bytes of the uploaded file.
    pub fn file(&self) -> Option<Vec<u8>> {
        let marker = b"Content-Type: audio/wav\r\n\r\n";
        let start = find(&self.body, marker)? + marker.len();
        let end = find(&self.body[start..], b"\r\n--")? + start;
        Some(self.body[start..end].to_vec())
    }
}

/// How to answer one request.
pub enum Reply {
    /// A status and a JSON body.
    Json(u16, String),
    /// Wait, then answer.
    Slow(Duration, u16, String),
    /// Success with a body of this many bytes.
    Huge(usize),
    /// Close without a word.
    Hang,
    /// A status, extra header lines and a JSON body.
    Headed(u16, Vec<(&'static str, String)>, String),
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
    let seen = read_request(&mut reader, &mut writer)?;
    let reply = rule(&seen);
    kept.lock().unwrap().push(seen);
    match reply {
        Reply::Json(status, body) => answer(&mut writer, status, body.as_bytes()),
        Reply::Slow(wait, status, body) => {
            thread::sleep(wait);
            answer(&mut writer, status, body.as_bytes())
        }
        Reply::Huge(bytes) => answer(&mut writer, 200, &vec![b' '; bytes]),
        Reply::Hang => Ok(()),
        Reply::Headed(status, headers, body) => {
            let extra: String = headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}\r\n"))
                .collect();
            let head = format!(
                "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\n{extra}\
                 Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            writer.write_all(head.as_bytes())?;
            writer.write_all(body.as_bytes())?;
            writer.flush()
        }
    }
}

/// The statuses every recogniser that speaks HTTP is tried with: the status, the
/// `Retry-After` sent with it, and the failure it must be.
pub fn failure_statuses() -> Vec<(u16, Option<&'static str>, shruti_hear::HearFailure)> {
    use shruti_hear::HearFailure;
    vec![
        (401, None, HearFailure::Auth { status: Some(401) }),
        (403, None, HearFailure::Auth { status: Some(403) }),
        (
            402,
            None,
            HearFailure::Quota {
                status: Some(402),
                retry_after_s: None,
            },
        ),
        (
            429,
            Some("17"),
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: Some(17),
            },
        ),
        (400, None, HearFailure::Rejected { status: 400 }),
        (500, None, HearFailure::Unavailable),
    ]
}

/// A reply of `status` with its `Retry-After`, if any.
pub fn failing(status: u16, retry_after: Option<&'static str>) -> Reply {
    let headers = retry_after
        .map(|seconds| vec![("Retry-After", seconds.to_owned())])
        .unwrap_or_default();
    Reply::Headed(status, headers, r#"{"error":"no"}"#.to_owned())
}

/// An `https://` address on this computer whose server does not speak TLS: it answers the
/// handshake with plain HTTP, so the handshake fails.
pub fn not_tls() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("https://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut hello = [0_u8; 512];
            let _read = std::io::Read::read(&mut stream, &mut hello);
            let _written =
                stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        }
    });
    address
}

fn read_request(reader: &mut impl BufRead, writer: &mut impl Write) -> std::io::Result<Seen> {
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
    if seen.header("expect") == Some("100-continue") {
        writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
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

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
