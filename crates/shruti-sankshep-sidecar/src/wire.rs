//! The decoder sidecar's protocol on its stdin and stdout. Every message is a body after its
//! length (`u32`, little-endian). The sidecar says it is ready once, with a JSON body; then each
//! request (a part's packets) gets one reply (its samples, or a refusal). A length is read and
//! checked before its body, so no body is ever longer than the protocol allows.
//!
//! - Request: `id u32 | pre_skip u32 | samples u32 | count u32 | count x (len u16 | bytes)`.
//! - Reply: `id u32 | status u8 | n u32 | n x i16`; status 0 decoded (`n` = `samples`), 1
//!   refused (a bad packet or too little sound; `n` = 0).

use std::io::{self, Read, Write};

/// The longest request body, in bytes.
pub const REQUEST_BYTES_MAX: usize = 4 << 20;
/// The longest reply body, in bytes.
pub const REPLY_BYTES_MAX: usize = 2 << 20;
/// The longest ready body, in bytes.
pub const READY_BYTES_MAX: usize = 4_096;
/// The most samples one part may have: 30 s at 16 kHz.
pub const SAMPLES_MAX: u32 = 480_000;
/// The longest pre-skip, in 16 kHz samples (80 ms).
pub const PRE_SKIP_MAX: u32 = 1_280;
/// The most packets of one part: 20 ms each, a little over 30 s.
pub const PACKETS_MAX: usize = 1_600;
/// The longest Opus packet (RFC 6716).
pub const PACKET_BYTES_MAX: usize = 1_275;

/// A part to decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Its number, given back with the reply.
    pub id: u32,
    /// Samples at 16 kHz to drop from the start of the decoded sound.
    pub pre_skip: u32,
    /// Samples wanted after the pre-skip: the part's length.
    pub samples: u32,
    /// The packets, in order.
    pub packets: Vec<Vec<u8>>,
}

/// What the sidecar answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The part's samples, exactly as many as asked for.
    Decoded {
        /// The request's number.
        id: u32,
        /// The samples.
        pcm: Vec<i16>,
    },
    /// A bad packet, or less sound than asked for.
    Refused {
        /// The request's number.
        id: u32,
    },
}

impl Reply {
    /// The number of the request it answers.
    #[must_use]
    pub const fn id(&self) -> u32 {
        match self {
            Reply::Decoded { id, .. } | Reply::Refused { id } => *id,
        }
    }
}

/// Why a request does not fit the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unfit {
    /// No sample asked for, or more than [`SAMPLES_MAX`].
    Samples,
    /// A pre-skip over [`PRE_SKIP_MAX`].
    PreSkip,
    /// No packet, or more than [`PACKETS_MAX`].
    Packets,
    /// An empty packet, or one over [`PACKET_BYTES_MAX`].
    PacketBytes,
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Unfit::Samples => "samples out of range",
            Unfit::PreSkip => "pre-skip out of range",
            Unfit::Packets => "packet count out of range",
            Unfit::PacketBytes => "packet size out of range",
        })
    }
}

impl std::error::Error for Unfit {}

impl Request {
    /// Checks the bounds of the protocol.
    ///
    /// # Errors
    ///
    /// The first bound it breaks.
    pub fn check(&self) -> Result<(), Unfit> {
        if self.samples == 0 || self.samples > SAMPLES_MAX {
            return Err(Unfit::Samples);
        }
        if self.pre_skip > PRE_SKIP_MAX {
            return Err(Unfit::PreSkip);
        }
        if self.packets.is_empty() || self.packets.len() > PACKETS_MAX {
            return Err(Unfit::Packets);
        }
        let fits = |packet: &Vec<u8>| !packet.is_empty() && packet.len() <= PACKET_BYTES_MAX;
        if !self.packets.iter().all(fits) {
            return Err(Unfit::PacketBytes);
        }
        Ok(())
    }

    /// The message's bytes, its length first.
    ///
    /// # Errors
    ///
    /// A request that breaks a bound ([`Request::check`]).
    pub fn encode(&self) -> Result<Vec<u8>, Unfit> {
        self.check()?;
        let mut body = Vec::new();
        for value in [
            self.id,
            self.pre_skip,
            self.samples,
            count_u32(self.packets.len()),
        ] {
            body.extend_from_slice(&value.to_le_bytes());
        }
        for packet in &self.packets {
            let length = u16::try_from(packet.len()).map_err(|_long| Unfit::PacketBytes)?;
            body.extend_from_slice(&length.to_le_bytes());
            body.extend_from_slice(packet);
        }
        Ok(framed(&body))
    }

    /// Reads a request body.
    ///
    /// # Errors
    ///
    /// Bytes that are not a request, or one that breaks a bound.
    pub fn decode(body: &[u8]) -> io::Result<Request> {
        let mut cursor = Cursor(body);
        let id = cursor.u32()?;
        let pre_skip = cursor.u32()?;
        let samples = cursor.u32()?;
        let count = usize::try_from(cursor.u32()?).map_err(|_big| invalid("count"))?;
        if count > PACKETS_MAX {
            return Err(invalid("too many packets"));
        }
        let mut packets = Vec::with_capacity(count);
        for _ in 0..count {
            let length = usize::from(cursor.u16()?);
            packets.push(cursor.take(length)?.to_vec());
        }
        cursor.end()?;
        let request = Request {
            id,
            pre_skip,
            samples,
            packets,
        };
        request
            .check()
            .map_err(|unfit| invalid(&unfit.to_string()))?;
        Ok(request)
    }
}

impl Reply {
    /// The message's bytes, its length first.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&self.id().to_le_bytes());
        match self {
            Reply::Decoded { pcm, .. } => {
                body.push(0);
                body.extend_from_slice(&count_u32(pcm.len()).to_le_bytes());
                for sample in pcm {
                    body.extend_from_slice(&sample.to_le_bytes());
                }
            }
            Reply::Refused { .. } => {
                body.push(1);
                body.extend_from_slice(&0_u32.to_le_bytes());
            }
        }
        framed(&body)
    }

    /// Reads a reply body.
    ///
    /// # Errors
    ///
    /// Bytes that are not a reply.
    pub fn decode(body: &[u8]) -> io::Result<Reply> {
        let mut cursor = Cursor(body);
        let id = cursor.u32()?;
        let status = cursor.u8()?;
        let count = usize::try_from(cursor.u32()?).map_err(|_big| invalid("count"))?;
        let bytes = cursor.take(count.checked_mul(2).ok_or_else(|| invalid("count"))?)?;
        cursor.end()?;
        match status {
            0 => Ok(Reply::Decoded {
                id,
                pcm: samples_of(bytes),
            }),
            1 if count == 0 => Ok(Reply::Refused { id }),
            _ => Err(invalid("status")),
        }
    }
}

/// The ready message's bytes: `{"ready":true,"decoder":"<name>"}`.
#[must_use]
pub fn ready(decoder: &str) -> Vec<u8> {
    let name: String = decoder
        .chars()
        .filter(|character| character.is_ascii_graphic() || *character == ' ')
        .filter(|character| *character != '"' && *character != '\\')
        .take(200)
        .collect();
    framed(format!("{{\"ready\":true,\"decoder\":\"{name}\"}}").as_bytes())
}

/// The decoder named by a ready body, when it is one.
#[must_use]
pub fn ready_decoder(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let rest = text.strip_prefix("{\"ready\":true,\"decoder\":\"")?;
    let name = rest.strip_suffix("\"}")?;
    (!name.contains('"')).then(|| name.to_owned())
}

/// Reads one body of at most `bytes_max` bytes; `Ok(None)` at the end of the stream before a
/// length.
///
/// # Errors
///
/// The stream's error, a stream that ends inside a message, or a length over the limit.
pub fn read_body(input: &mut dyn Read, bytes_max: usize) -> io::Result<Option<Vec<u8>>> {
    let mut head = [0_u8; 4];
    let mut got = 0;
    while got < head.len() {
        let rest = head.get_mut(got..).unwrap_or_default();
        match input.read(rest) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => got = got.saturating_add(read),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let length = usize::try_from(u32::from_le_bytes(head)).map_err(|_big| invalid("length"))?;
    if length > bytes_max {
        return Err(invalid("message too long"));
    }
    let mut body = vec![0_u8; length];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Writes bytes already framed and flushes.
///
/// # Errors
///
/// The stream's error.
pub fn write_framed(out: &mut dyn Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(bytes)?;
    out.flush()
}

/// A body after its length.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len().saturating_add(4));
    out.extend_from_slice(&count_u32(body.len()).to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A count as `u32`; every count of the protocol is far below its limit.
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Little-endian samples of whole pairs of bytes.
fn samples_of(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .filter_map(|pair| <[u8; 2]>::try_from(pair).ok())
        .map(i16::from_le_bytes)
        .collect()
}

/// An error for bytes that do not fit.
fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// Reads a body from the front.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    /// The next `count` bytes.
    fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        let (head, rest) = self
            .0
            .split_at_checked(count)
            .ok_or_else(|| invalid("short"))?;
        self.0 = rest;
        Ok(head)
    }

    fn u8(&mut self) -> io::Result<u8> {
        let byte = self.take(1)?;
        byte.first().copied().ok_or_else(|| invalid("short"))
    }

    fn u16(&mut self) -> io::Result<u16> {
        let bytes = <[u8; 2]>::try_from(self.take(2)?).map_err(|_short| invalid("short"))?;
        Ok(u16::from_le_bytes(bytes))
    }

    fn u32(&mut self) -> io::Result<u32> {
        let bytes = <[u8; 4]>::try_from(self.take(4)?).map_err(|_short| invalid("short"))?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// Fails when bytes are left.
    fn end(&self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(invalid("trailing bytes"))
        }
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::as_conversions)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            id: 7,
            pre_skip: 104,
            samples: 640,
            packets: vec![vec![1, 2, 3], vec![4; 1_275]],
        }
    }

    // covers: REQ-SANKSHEP-010
    #[test]
    fn a_request_and_a_reply_read_back_as_written() {
        let bytes = request().encode().unwrap();
        let body = read_body(&mut bytes.as_slice(), REQUEST_BYTES_MAX)
            .unwrap()
            .unwrap();
        assert_eq!(Request::decode(&body).unwrap(), request());
        for reply in [
            Reply::Decoded {
                id: 7,
                pcm: vec![1, -1, i16::MAX, i16::MIN],
            },
            Reply::Refused { id: 9 },
        ] {
            let bytes = reply.encode();
            let body = read_body(&mut bytes.as_slice(), REPLY_BYTES_MAX)
                .unwrap()
                .unwrap();
            assert_eq!(Reply::decode(&body).unwrap(), reply);
        }
        let ready_bytes = ready("libopus 1.6.1");
        let body = read_body(&mut ready_bytes.as_slice(), READY_BYTES_MAX)
            .unwrap()
            .unwrap();
        assert_eq!(ready_decoder(&body).as_deref(), Some("libopus 1.6.1"));
    }

    // covers: REQ-SANKSHEP-010
    #[test]
    fn a_request_out_of_bounds_is_never_sent_or_taken() {
        let mut wide = request();
        wide.packets.push(vec![0; 1_276]);
        assert_eq!(wide.encode(), Err(Unfit::PacketBytes));
        let mut none = request();
        none.samples = 0;
        assert_eq!(none.encode(), Err(Unfit::Samples));
        let mut skip = request();
        skip.pre_skip = PRE_SKIP_MAX + 1;
        assert_eq!(skip.encode(), Err(Unfit::PreSkip));
        let mut long = 5_000_000_u32.to_le_bytes().to_vec();
        long.extend_from_slice(&[0; 16]);
        assert!(read_body(&mut long.as_slice(), REQUEST_BYTES_MAX).is_err());
        let bytes = request().encode().unwrap();
        assert!(Request::decode(&bytes[4..bytes.len() - 1]).is_err());
        assert!(read_body(&mut [].as_slice(), 10).unwrap().is_none());
    }
}
