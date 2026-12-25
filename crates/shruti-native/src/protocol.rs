//! The messages between a host and its worker, and their bytes. Both sides use this file.
//!
//! A message is a header of 16 bytes and a body:
//!
//! ```text
//! magic "SN" (2) | version (1) | kind (1) | body length u32 (4) | FNV-1a of the body u64 (8)
//! ```
//!
//! Numbers are little-endian; a text is a u32 byte count and UTF-8; sound is a u32 sample count
//! and PCM16 samples. A message the reader does not understand is a [`ProtocolError`], never a
//! panic. `Debug` of every message shows lengths, never sound, words or heard text.

use std::fmt;

use shruti_core::{Permille, SampleRate, Spoken, fnv1a};

/// The version of these messages. A new meaning gets a new version, never an old tag.
pub const PROTOCOL_VERSION: u8 = 1;

/// The first two bytes of every message.
pub const MAGIC: [u8; 2] = *b"SN";

/// Bytes in a header.
pub const HEADER_BYTES: usize = 16;

/// The largest body: 32 MiB holds about 17 minutes of 16 kHz sound, far more than a part.
pub const BODY_BYTES_MAX: u32 = 32 * 1024 * 1024;

/// The confidence value that stands for "none".
const NO_CONFIDENCE: u16 = u16::MAX;

/// A job: hear this sound.
#[derive(Clone, PartialEq, Eq)]
pub struct HearJob {
    /// The job's number, answered back.
    pub id: u64,
    /// The sound's sample rate.
    pub sample_rate: SampleRate,
    /// The language's code.
    pub language: String,
    /// The language's word list.
    pub words: Vec<String>,
    /// Mono 16-bit samples.
    pub pcm: Vec<i16>,
}

/// A job: find the speech in this sound.
#[derive(Clone, PartialEq, Eq)]
pub struct DetectJob {
    /// The job's number, answered back.
    pub id: u64,
    /// The sound's sample rate.
    pub sample_rate: SampleRate,
    /// Mono 16-bit samples.
    pub pcm: Vec<i16>,
}

/// A stretch of speech, in samples from the start of the job's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeechSpan {
    /// The first sample of speech.
    pub start: u64,
    /// The sample after the last.
    pub end: u64,
}

/// Why a worker did not do a job, as it says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JobFailure {
    /// The job asks for what the engine does not take: a language, sample rate or kind of job.
    Refused,
    /// The engine failed on it.
    Error,
}

/// One message.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Message {
    /// Worker to host: the engine is loaded.
    Ready {
        /// The engine's kind.
        engine: String,
        /// It hears.
        hears: bool,
        /// It finds speech.
        detects: bool,
    },
    /// Host to worker.
    Hear(HearJob),
    /// Worker to host: the text of a hear job.
    Heard {
        /// The job.
        id: u64,
        /// The text.
        text: Spoken,
        /// Its confidence, when the engine gives one.
        confidence: Option<Permille>,
    },
    /// Host to worker.
    Detect(DetectJob),
    /// Worker to host: the speech in a detect job's sound.
    Speech {
        /// The job.
        id: u64,
        /// The stretches, in order.
        spans: Vec<SpeechSpan>,
    },
    /// Worker to host: a job not done.
    Failed {
        /// The job.
        id: u64,
        /// Why.
        reason: JobFailure,
    },
    /// Host to worker: finish and leave.
    Stop,
}

/// Why bytes are not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProtocolError {
    /// The header does not start with [`MAGIC`].
    BadMagic,
    /// Another version of the protocol.
    BadVersion(u8),
    /// A kind this version does not have.
    UnknownKind(u8),
    /// A body longer than [`BODY_BYTES_MAX`], or a list longer than its body.
    TooLong,
    /// The body does not match its checksum.
    BadChecksum,
    /// The body ends before its fields do.
    Truncated,
    /// The body goes on after its fields.
    TrailingBytes,
    /// A text that is not UTF-8.
    BadText,
    /// A field out of its range.
    BadValue,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "worker protocol: {self:?}")
    }
}

impl std::error::Error for ProtocolError {}

/// A checked header: what kind of body follows and how long it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The kind tag.
    pub kind: u8,
    /// Bytes in the body.
    pub body_bytes: u32,
    /// FNV-1a of the body.
    pub checksum: u64,
}

/// The kind tags. A tag never changes meaning.
mod kind {
    pub const READY: u8 = 1;
    pub const HEAR: u8 = 2;
    pub const HEARD: u8 = 3;
    pub const DETECT: u8 = 4;
    pub const SPEECH: u8 = 5;
    pub const FAILED: u8 = 6;
    pub const STOP: u8 = 7;
}

/// The bytes of a message, header included.
///
/// # Errors
///
/// [`ProtocolError::TooLong`] when the body would pass [`BODY_BYTES_MAX`].
pub fn encode(message: &Message) -> Result<Vec<u8>, ProtocolError> {
    let mut body = Body::default();
    let tag = body.message(message)?;
    let body = body.bytes;
    let body_bytes = u32::try_from(body.len()).map_err(|_| ProtocolError::TooLong)?;
    if body_bytes > BODY_BYTES_MAX {
        return Err(ProtocolError::TooLong);
    }
    let mut out = Vec::with_capacity(HEADER_BYTES.saturating_add(body.len()));
    out.extend_from_slice(&MAGIC);
    out.push(PROTOCOL_VERSION);
    out.push(tag);
    out.extend_from_slice(&body_bytes.to_le_bytes());
    out.extend_from_slice(&fnv1a(&body).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Reads a header.
///
/// # Errors
///
/// A wrong magic, version or kind, or a body longer than [`BODY_BYTES_MAX`].
pub fn read_header(bytes: &[u8; HEADER_BYTES]) -> Result<Header, ProtocolError> {
    let mut reader = Reader { rest: bytes };
    if reader.take(2)? != MAGIC {
        return Err(ProtocolError::BadMagic);
    }
    let version = reader.u8()?;
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::BadVersion(version));
    }
    let kind = reader.u8()?;
    if !(kind::READY..=kind::STOP).contains(&kind) {
        return Err(ProtocolError::UnknownKind(kind));
    }
    let body_bytes = reader.u32()?;
    if body_bytes > BODY_BYTES_MAX {
        return Err(ProtocolError::TooLong);
    }
    let checksum = reader.u64()?;
    Ok(Header {
        kind,
        body_bytes,
        checksum,
    })
}

/// Reads a body of the kind its header named.
///
/// # Errors
///
/// A body that does not match its checksum or its kind's fields.
pub fn read_body(header: Header, body: &[u8]) -> Result<Message, ProtocolError> {
    if fnv1a(body) != header.checksum {
        return Err(ProtocolError::BadChecksum);
    }
    let mut reader = Reader { rest: body };
    let message = reader.message(header.kind)?;
    if !reader.rest.is_empty() {
        return Err(ProtocolError::TrailingBytes);
    }
    Ok(message)
}

/// Reads one whole message from bytes that hold exactly it.
///
/// # Errors
///
/// Any [`ProtocolError`].
pub fn decode(bytes: &[u8]) -> Result<Message, ProtocolError> {
    let (head, body) = bytes
        .split_first_chunk::<HEADER_BYTES>()
        .ok_or(ProtocolError::Truncated)?;
    let header = read_header(head)?;
    if u32::try_from(body.len()).ok() != Some(header.body_bytes) {
        return Err(ProtocolError::Truncated);
    }
    read_body(header, body)
}

/// A body being written.
#[derive(Default)]
struct Body {
    bytes: Vec<u8>,
}

impl Body {
    /// Writes a message's fields; returns its kind tag.
    fn message(&mut self, message: &Message) -> Result<u8, ProtocolError> {
        match message {
            Message::Ready {
                engine,
                hears,
                detects,
            } => {
                self.text(engine)?;
                self.bytes.push(u8::from(*hears));
                self.bytes.push(u8::from(*detects));
                Ok(kind::READY)
            }
            Message::Hear(job) => self.hear(job).map(|()| kind::HEAR),
            Message::Heard {
                id,
                text,
                confidence,
            } => {
                self.u64(*id);
                self.text(text.as_str())?;
                let value = confidence.map_or(NO_CONFIDENCE, Permille::get);
                self.bytes.extend_from_slice(&value.to_le_bytes());
                Ok(kind::HEARD)
            }
            Message::Detect(job) => self.detect(job).map(|()| kind::DETECT),
            Message::Speech { id, spans } => self.speech(*id, spans).map(|()| kind::SPEECH),
            Message::Failed { id, reason } => {
                self.u64(*id);
                self.bytes.push(failure_tag(*reason));
                Ok(kind::FAILED)
            }
            Message::Stop => Ok(kind::STOP),
        }
    }

    fn hear(&mut self, job: &HearJob) -> Result<(), ProtocolError> {
        self.u64(job.id);
        self.u32(job.sample_rate.0);
        self.text(&job.language)?;
        self.count(job.words.len())?;
        for word in &job.words {
            self.text(word)?;
        }
        self.pcm(&job.pcm)
    }

    fn detect(&mut self, job: &DetectJob) -> Result<(), ProtocolError> {
        self.u64(job.id);
        self.u32(job.sample_rate.0);
        self.pcm(&job.pcm)
    }

    fn speech(&mut self, id: u64, spans: &[SpeechSpan]) -> Result<(), ProtocolError> {
        self.u64(id);
        self.count(spans.len())?;
        for span in spans {
            self.u64(span.start);
            self.u64(span.end);
        }
        Ok(())
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn count(&mut self, count: usize) -> Result<(), ProtocolError> {
        let count = u32::try_from(count).map_err(|_| ProtocolError::TooLong)?;
        self.u32(count);
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), ProtocolError> {
        self.count(text.len())?;
        self.bytes.extend_from_slice(text.as_bytes());
        Ok(())
    }

    fn pcm(&mut self, pcm: &[i16]) -> Result<(), ProtocolError> {
        self.count(pcm.len())?;
        self.bytes.reserve(pcm.len().saturating_mul(2));
        for sample in pcm {
            self.bytes.extend_from_slice(&sample.to_le_bytes());
        }
        Ok(())
    }
}

/// Bytes being read.
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Reads the fields of a message of this kind.
    fn message(&mut self, tag: u8) -> Result<Message, ProtocolError> {
        match tag {
            kind::READY => Ok(Message::Ready {
                engine: self.text()?,
                hears: self.flag()?,
                detects: self.flag()?,
            }),
            kind::HEAR => self.hear().map(Message::Hear),
            kind::HEARD => self.heard(),
            kind::DETECT => self.detect().map(Message::Detect),
            kind::SPEECH => self.speech(),
            kind::FAILED => Ok(Message::Failed {
                id: self.u64()?,
                reason: failure_of(self.u8()?)?,
            }),
            kind::STOP => Ok(Message::Stop),
            other => Err(ProtocolError::UnknownKind(other)),
        }
    }

    fn hear(&mut self) -> Result<HearJob, ProtocolError> {
        let id = self.u64()?;
        let sample_rate = SampleRate(self.u32()?);
        let language = self.text()?;
        let count = self.count(4)?;
        let mut words = Vec::with_capacity(count);
        for _ in 0..count {
            words.push(self.text()?);
        }
        let pcm = self.pcm()?;
        Ok(HearJob {
            id,
            sample_rate,
            language,
            words,
            pcm,
        })
    }

    fn heard(&mut self) -> Result<Message, ProtocolError> {
        let id = self.u64()?;
        let text = Spoken::new(self.text()?);
        let raw = u16::from_le_bytes(self.array()?);
        let confidence = if raw == NO_CONFIDENCE {
            None
        } else {
            Some(Permille::new(raw).ok_or(ProtocolError::BadValue)?)
        };
        Ok(Message::Heard {
            id,
            text,
            confidence,
        })
    }

    fn detect(&mut self) -> Result<DetectJob, ProtocolError> {
        Ok(DetectJob {
            id: self.u64()?,
            sample_rate: SampleRate(self.u32()?),
            pcm: self.pcm()?,
        })
    }

    fn speech(&mut self) -> Result<Message, ProtocolError> {
        let id = self.u64()?;
        let count = self.count(16)?;
        let mut spans = Vec::with_capacity(count);
        for _ in 0..count {
            let (start, end) = (self.u64()?, self.u64()?);
            if end < start {
                return Err(ProtocolError::BadValue);
            }
            spans.push(SpeechSpan { start, end });
        }
        Ok(Message::Speech { id, spans })
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], ProtocolError> {
        let (taken, rest) = self
            .rest
            .split_at_checked(length)
            .ok_or(ProtocolError::Truncated)?;
        self.rest = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        let (taken, rest) = self
            .rest
            .split_first_chunk::<N>()
            .ok_or(ProtocolError::Truncated)?;
        self.rest = rest;
        Ok(*taken)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        self.array::<1>().map(u8::from_le_bytes)
    }

    fn flag(&mut self) -> Result<bool, ProtocolError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ProtocolError::BadValue),
        }
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        self.array().map(u64::from_le_bytes)
    }

    /// A count of items of at least `item_bytes` each; refused when the rest cannot hold them,
    /// so a lying count never reserves memory.
    fn count(&mut self, item_bytes: usize) -> Result<usize, ProtocolError> {
        let count = usize::try_from(self.u32()?).map_err(|_| ProtocolError::TooLong)?;
        if count.saturating_mul(item_bytes) > self.rest.len() {
            return Err(ProtocolError::TooLong);
        }
        Ok(count)
    }

    fn text(&mut self) -> Result<String, ProtocolError> {
        let length = self.count(1)?;
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| ProtocolError::BadText)
    }

    fn pcm(&mut self) -> Result<Vec<i16>, ProtocolError> {
        let count = self.count(2)?;
        let bytes = self.take(count.saturating_mul(2))?;
        // `take` gave exactly `count * 2` bytes, so no odd byte is left over.
        let (pairs, _) = bytes.as_chunks::<2>();
        Ok(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
    }
}

/// The tag of a job failure.
const fn failure_tag(reason: JobFailure) -> u8 {
    match reason {
        JobFailure::Refused => 1,
        JobFailure::Error => 2,
    }
}

/// The job failure of a tag.
const fn failure_of(tag: u8) -> Result<JobFailure, ProtocolError> {
    match tag {
        1 => Ok(JobFailure::Refused),
        2 => Ok(JobFailure::Error),
        _ => Err(ProtocolError::BadValue),
    }
}

impl fmt::Debug for HearJob {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HearJob")
            .field("id", &self.id)
            .field("sample_rate", &self.sample_rate)
            .field("language", &self.language)
            .field("words", &self.words.len())
            .field("samples", &self.pcm.len())
            .finish()
    }
}

impl fmt::Debug for DetectJob {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DetectJob")
            .field("id", &self.id)
            .field("sample_rate", &self.sample_rate)
            .field("samples", &self.pcm.len())
            .finish()
    }
}

impl fmt::Debug for Message {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Ready { engine, .. } => write!(formatter, "Ready({engine})"),
            Message::Hear(job) => write!(formatter, "{job:?}"),
            Message::Heard { id, text, .. } => write!(formatter, "Heard({id}, {text:?})"),
            Message::Detect(job) => write!(formatter, "{job:?}"),
            Message::Speech { id, spans } => write!(formatter, "Speech({id}, {})", spans.len()),
            Message::Failed { id, reason } => write!(formatter, "Failed({id}, {reason:?})"),
            Message::Stop => formatter.write_str("Stop"),
        }
    }
}
