//! Messages over a byte stream: the worker's stdin and stdout. A header is read and checked
//! before its body is, so a body is never longer than the protocol's limit.

use std::io::{self, Read, Write};

use crate::protocol::{HEADER_BYTES, Message, ProtocolError, encode, read_body, read_header};

/// Reads interrupted by signals in a row before reading gives up.
const INTERRUPTS_MAX: u32 = 64;

/// Why no message was read.
#[derive(Debug)]
#[non_exhaustive]
pub enum WireError {
    /// The stream ended between two messages: the other side left.
    Closed,
    /// The stream failed or ended inside a message.
    Io(io::ErrorKind),
    /// The bytes are not a message.
    Protocol(ProtocolError),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::Closed => formatter.write_str("worker stream closed"),
            WireError::Io(kind) => write!(formatter, "worker stream: {kind}"),
            WireError::Protocol(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for WireError {}

/// Writes one message and flushes it.
///
/// # Errors
///
/// The stream's error, or [`io::ErrorKind::InvalidInput`] for a message too long to send.
pub fn write_message(out: &mut dyn Write, message: &Message) -> io::Result<()> {
    let bytes =
        encode(message).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    out.write_all(&bytes)?;
    out.flush()
}

/// Reads one message.
///
/// # Errors
///
/// [`WireError::Closed`] at the end of the stream before a header, otherwise the stream's or the
/// protocol's error.
pub fn read_message(input: &mut dyn Read) -> Result<Message, WireError> {
    let mut head = [0_u8; HEADER_BYTES];
    let first = read_some(input, &mut head)?;
    if first == 0 {
        return Err(WireError::Closed);
    }
    let rest = head.get_mut(first..).unwrap_or_default();
    input
        .read_exact(rest)
        .map_err(|error| WireError::Io(error.kind()))?;
    let header = read_header(&head).map_err(WireError::Protocol)?;
    // The body grows as its bytes come, so a header that lies about its length reserves
    // nothing that was not sent.
    let mut body = Vec::new();
    let mut limited = (&mut *input).take(u64::from(header.body_bytes));
    let _read = limited
        .read_to_end(&mut body)
        .map_err(|error| WireError::Io(error.kind()))?;
    if u32::try_from(body.len()).ok() != Some(header.body_bytes) {
        return Err(WireError::Io(io::ErrorKind::UnexpectedEof));
    }
    read_body(header, &body).map_err(WireError::Protocol)
}

/// Reads at least one byte into `buffer`, or none at the end of the stream; retries when
/// interrupted by a signal, a bounded number of times.
fn read_some(input: &mut dyn Read, buffer: &mut [u8]) -> Result<usize, WireError> {
    for _ in 0..INTERRUPTS_MAX {
        match input.read(buffer) {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(WireError::Io(error.kind())),
        }
    }
    Err(WireError::Io(io::ErrorKind::Interrupted))
}
