//! The WebSocket under a streaming provider: the address checked, TLS by rustls on *ring* with
//! the system's trusted roots, and the thread that moves a stream's sound out and its words in.
//!
//! A provider says what it speaks through [`Wire`]; this module does the rest. The thread reads
//! with a short timeout, so it sends sound as it comes while it waits for words. When the handle
//! is dropped the thread closes the socket and ends.

use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use shruti_hear::HearFailure;
use tungstenite::http::Uri;
use tungstenite::{ClientRequestBuilder, HandshakeError, Message, WebSocket};

use crate::stream::{Chunk, Event, LiveStream, Piped};

/// How long one read waits for the service before the thread looks for sound to send.
const READ_SLICE: Duration = Duration::from_millis(10);
/// How long a write may wait on a service that does not read.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often a quiet stream tells the service it is still there.
const KEEPALIVE_EVERY: Duration = Duration::from_secs(8);
/// How long connecting may take, by default.
pub const STREAM_CONNECT_DEFAULT_MS: u64 = 5_000;
/// Chunks of sound a stream queues before it drops sound, by default.
pub const STREAM_QUEUE_DEFAULT: usize = 64;

/// Why a streamer could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StreamSetupError {
    /// The address is not a `wss://` (or loopback `ws://`) address.
    BadAddress,
    /// Plain `ws://` to another computer: only loopback may go unencrypted.
    PlainSocket,
    /// The model name is empty or holds a character a query cannot carry plainly.
    BadModel,
    /// The system's trusted roots could not be read.
    Tls,
}

impl std::fmt::Display for StreamSetupError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            StreamSetupError::BadAddress => "the address is not a wss:// address",
            StreamSetupError::PlainSocket => "plain ws:// is only for this computer",
            StreamSetupError::BadModel => "the model name is not plain text",
            StreamSetupError::Tls => "the trusted roots could not be read",
        })
    }
}

impl std::error::Error for StreamSetupError {}

/// What a provider speaks over the socket.
pub(crate) trait Wire: Send + 'static {
    /// The first message, sent once connected.
    fn opening(&mut self) -> Option<Message>;
    /// The messages carrying `sound`.
    fn audio(&mut self, sound: &[i16]) -> Vec<Message>;
    /// The message ending the sound, and whether the stream is finished once it is sent.
    fn finish(&mut self) -> (Message, bool);
    /// A message telling the service a quiet stream is still there.
    fn keepalive(&mut self) -> Option<Message>;
    /// What a text message of the service says.
    fn heard(&mut self, text: &str) -> Vec<Event>;
}

/// Where and how a stream connects.
#[derive(Clone)]
pub(crate) struct Dial {
    /// The whole address, query included.
    pub(crate) url: String,
    /// Headers of the handshake (the key among them).
    pub(crate) headers: Vec<(String, String)>,
    /// TLS settings, for `wss://`.
    pub(crate) tls: Arc<rustls::ClientConfig>,
    /// How long connecting may take.
    pub(crate) connect_timeout: Duration,
    /// Chunks queued before sound is dropped.
    pub(crate) queue: usize,
    /// The most samples sent in one message.
    pub(crate) samples_max: usize,
}

/// Checks a streaming address: `wss://`, or `ws://` to this computer.
pub(crate) fn checked_address(address: &str) -> Result<String, StreamSetupError> {
    let uri: Uri = address.parse().map_err(|_| StreamSetupError::BadAddress)?;
    let host = uri.host().ok_or(StreamSetupError::BadAddress)?;
    match uri.scheme_str() {
        Some("wss") => Ok(address.to_owned()),
        Some("ws") if is_loopback(host) => Ok(address.to_owned()),
        Some("ws") => Err(StreamSetupError::PlainSocket),
        _ => Err(StreamSetupError::BadAddress),
    }
}

/// True for a host on this computer.
fn is_loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The cryptography of TLS: *ring*, as `shruti-hear` uses it.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// TLS settings: rustls on ring, verifying with the system's trusted roots.
pub(crate) fn tls_config() -> Result<Arc<rustls::ClientConfig>, StreamSetupError> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(ring_provider()))
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier)
        .map_err(|_| StreamSetupError::Tls)?
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Joins query pairs, each value percent-encoded.
pub(crate) fn query(pairs: &[(&str, &str)]) -> String {
    let encoded: Vec<String> = pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", percent(value)))
        .collect();
    encoded.join("&")
}

/// A value percent-encoded for a query: unreserved characters as they are, every other byte
/// as `%XX`.
fn percent(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The language code a service takes: the primary subtag, lower case, two or three letters.
pub(crate) fn language_code(language: &str) -> Option<String> {
    let primary = language.split(['-', '_']).next()?;
    let letters = primary.len();
    let plain = (2..=3).contains(&letters) && primary.bytes().all(|b| b.is_ascii_alphabetic());
    plain.then(|| primary.to_ascii_lowercase())
}

/// Starts a stream: its thread connects and speaks `wire`; the handle comes back at once.
pub(crate) fn open(dial: Dial, wire: Box<dyn Wire>) -> Result<Box<dyn LiveStream>, HearFailure> {
    let (audio_in, audio_out) = mpsc::sync_channel(dial.queue.max(1));
    let (events_in, events_out) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("setu-stream".to_owned())
        .spawn(move || run(&dial, wire, &audio_out, &events_in));
    match spawned {
        Ok(_thread) => Ok(Box::new(Piped::new(audio_in, events_out))),
        Err(_) => Err(HearFailure::Unavailable),
    }
}

/// The thread of one stream.
fn run(dial: &Dial, mut wire: Box<dyn Wire>, audio: &Receiver<Chunk>, events: &Sender<Event>) {
    if let Err(why) = session(dial, wire.as_mut(), audio, events) {
        let _gone = events.send(Event::Failed(why));
    }
}

/// Sound the handle queued, taken without waiting.
#[derive(Default)]
struct Outgoing {
    sound: Vec<i16>,
    finish: bool,
    gone: bool,
}

/// Takes queued sound, up to `samples_max`, and whether the sound ended or the handle went.
fn outgoing(audio: &Receiver<Chunk>, samples_max: usize) -> Outgoing {
    let mut out = Outgoing::default();
    while out.sound.len() < samples_max {
        match audio.try_recv() {
            Ok(Chunk::Sound(sound)) => out.sound.extend_from_slice(&sound),
            Ok(Chunk::Finish) => {
                out.finish = true;
                break;
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                out.gone = true;
                break;
            }
        }
    }
    out
}

/// What one stream's thread keeps between turns.
struct Turn<'w> {
    socket: WebSocket<Socket>,
    wire: &'w mut dyn Wire,
    last_sent: Instant,
    samples_max: usize,
}

/// One connection, from connecting to the last words. `Ok` when it ended as asked.
fn session(
    dial: &Dial,
    wire: &mut dyn Wire,
    audio: &Receiver<Chunk>,
    events: &Sender<Event>,
) -> Result<(), HearFailure> {
    let socket = connect(dial)?;
    let mut turn = Turn {
        socket,
        wire,
        last_sent: Instant::now(),
        samples_max: dial.samples_max.max(1),
    };
    if let Some(first) = turn.wire.opening() {
        turn.send(first)?;
    }
    loop {
        let out = outgoing(audio, turn.samples_max);
        if out.gone {
            let _closing = turn.socket.close(None);
            return Ok(());
        }
        if turn.send_out(out, events)? {
            return Ok(());
        }
        if turn.read(events)? {
            return Ok(());
        }
    }
}

impl Turn<'_> {
    /// Sends one message.
    fn send(&mut self, message: Message) -> Result<(), HearFailure> {
        self.socket
            .send(message)
            .map_err(|error| failure_of(&error))?;
        self.last_sent = Instant::now();
        Ok(())
    }

    /// Sends queued sound, the end of the sound, or a keepalive; true when finished.
    fn send_out(&mut self, out: Outgoing, events: &Sender<Event>) -> Result<bool, HearFailure> {
        if !out.sound.is_empty() {
            for message in self.wire.audio(&out.sound) {
                self.send(message)?;
            }
        }
        if out.finish {
            let (message, done) = self.wire.finish();
            self.send(message)?;
            if done {
                let _gone = events.send(Event::Finished);
            }
            return Ok(done);
        }
        if self.last_sent.elapsed() >= KEEPALIVE_EVERY
            && let Some(message) = self.wire.keepalive()
        {
            self.send(message)?;
        }
        Ok(false)
    }

    /// Reads for one slice of time; true when the service finished.
    fn read(&mut self, events: &Sender<Event>) -> Result<bool, HearFailure> {
        let text = match self.socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => return Err(HearFailure::Unavailable),
            Ok(Message::Binary(_) | Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {
                return Ok(false);
            }
            Err(tungstenite::Error::Io(error)) if is_quiet(&error) => return Ok(false),
            Err(error) => return Err(failure_of(&error)),
        };
        for event in self.wire.heard(text.as_str()) {
            match event {
                Event::Failed(why) => return Err(why),
                Event::Finished => {
                    let _gone = events.send(Event::Finished);
                    return Ok(true);
                }
                Event::Words(words) => {
                    let _gone = events.send(Event::Words(words));
                }
            }
        }
        Ok(false)
    }
}

/// True for a read that only timed out.
fn is_quiet(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// The failure a socket error stands for: the handshake's HTTP status (with its
/// `Retry-After`) as [`HearFailure::of_http_status`] reads it, a failed TLS handshake as `Tls`.
fn failure_of(error: &tungstenite::Error) -> HearFailure {
    match error {
        tungstenite::Error::Io(io) if crate::failure::is_tls(io) => HearFailure::Tls,
        tungstenite::Error::Io(io) if io.kind() == io::ErrorKind::TimedOut => HearFailure::TimedOut,
        tungstenite::Error::Http(response) => crate::failure::failure_of_response(&**response),
        tungstenite::Error::Io(_)
        | tungstenite::Error::ConnectionClosed
        | tungstenite::Error::AlreadyClosed => HearFailure::Unavailable,
        tungstenite::Error::Tls(_) => HearFailure::Tls,
        tungstenite::Error::Capacity(_)
        | tungstenite::Error::Protocol(_)
        | tungstenite::Error::WriteBufferFull(_)
        | tungstenite::Error::Utf8(_)
        | tungstenite::Error::AttackAttempt
        | tungstenite::Error::Url(_)
        | tungstenite::Error::HttpFormat(_) => HearFailure::Broken,
    }
}

/// The failure a service's error code (an HTTP status in a message) stands for.
pub(crate) fn failure_of_status(status: u16) -> HearFailure {
    HearFailure::of_http_status(status, None)
}

/// Connects, with TLS for `wss://`, and does the WebSocket handshake.
fn connect(dial: &Dial) -> Result<WebSocket<Socket>, HearFailure> {
    let uri: Uri = dial.url.parse().map_err(|_| HearFailure::Refused)?;
    let host = uri.host().ok_or(HearFailure::Refused)?;
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let secure = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let tcp = tcp_to(&bare, port, dial.connect_timeout)?;
    tcp.set_read_timeout(Some(dial.connect_timeout))
        .and_then(|()| tcp.set_write_timeout(Some(WRITE_TIMEOUT)))
        .and_then(|()| tcp.set_nodelay(true))
        .map_err(|_| HearFailure::Unavailable)?;
    let stream = if secure {
        Socket::tls(&dial.tls, bare, tcp)?
    } else {
        Socket::Plain(tcp)
    };
    let mut request = ClientRequestBuilder::new(uri);
    for (name, value) in &dial.headers {
        request = request.with_header(name.clone(), value.clone());
    }
    let (socket, _response) =
        tungstenite::client(request, stream).map_err(|error| match error {
            HandshakeError::Failure(error) => failure_of(&error),
            HandshakeError::Interrupted(_) => HearFailure::TimedOut,
        })?;
    socket
        .get_ref()
        .tcp()
        .set_read_timeout(Some(READ_SLICE))
        .map_err(|_| HearFailure::Unavailable)?;
    Ok(socket)
}

/// A TCP connection to the first address of `host` that answers within `timeout`.
fn tcp_to(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, HearFailure> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|_| HearFailure::Unavailable)?;
    for address in addresses {
        if let Ok(tcp) = TcpStream::connect_timeout(&address, timeout) {
            return Ok(tcp);
        }
    }
    Err(HearFailure::Unavailable)
}

/// The byte stream under the WebSocket: plain for loopback, TLS otherwise.
enum Socket {
    /// `ws://` to this computer.
    Plain(TcpStream),
    /// `wss://`.
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Socket {
    /// TLS over `tcp` to `host`.
    fn tls(
        config: &Arc<rustls::ClientConfig>,
        host: String,
        tcp: TcpStream,
    ) -> Result<Socket, HearFailure> {
        let name =
            rustls::pki_types::ServerName::try_from(host).map_err(|_| HearFailure::Refused)?;
        let connection = rustls::ClientConnection::new(Arc::clone(config), name)
            .map_err(|_| HearFailure::Error)?;
        Ok(Socket::Tls(Box::new(rustls::StreamOwned::new(
            connection, tcp,
        ))))
    }

    /// The TCP connection under it.
    fn tcp(&self) -> &TcpStream {
        match self {
            Socket::Plain(tcp) => tcp,
            Socket::Tls(tls) => tls.get_ref(),
        }
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Socket::Plain(tcp) => tcp.read(buffer),
            Socket::Tls(tls) => tls.read(buffer),
        }
    }
}

impl Write for Socket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Socket::Plain(tcp) => tcp.write(buffer),
            Socket::Tls(tls) => tls.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Socket::Plain(tcp) => tcp.flush(),
            Socket::Tls(tls) => tls.flush(),
        }
    }
}
