//! The worker's side: an [`Engine`] behind the protocol. The worker binaries call [`serve`] with
//! their engine and their stdin and stdout. Nothing here prints sound or text.

pub mod arguments;
#[cfg(any(
    feature = "sherpa",
    feature = "whisper",
    feature = "onnx",
    feature = "tflite"
))]
pub mod engines;
pub mod isolate;
#[cfg(any(
    feature = "sherpa",
    feature = "whisper",
    feature = "onnx",
    feature = "tflite"
))]
mod pcm;

use std::io::{Read, Write};

use shruti_core::{Permille, Spoken};

use crate::protocol::{DetectJob, HearJob, JobFailure, Message, SpeechSpan};
use crate::wire::{WireError, read_message, write_message};

/// A speech engine inside a worker. One job at a time.
pub trait Engine {
    /// The engine's kind, as the worker was asked for it.
    fn kind(&self) -> &str;

    /// True when it hears.
    fn hears(&self) -> bool;

    /// True when it finds speech.
    fn detects(&self) -> bool;

    /// Hears a clip; the clip is never empty.
    ///
    /// # Errors
    ///
    /// Why it was not heard.
    fn hear(&mut self, job: &HearJob) -> Result<(Spoken, Option<Permille>), JobFailure>;

    /// Finds the speech in a clip; the clip is never empty.
    ///
    /// # Errors
    ///
    /// Why it was not done.
    fn detect(&mut self, job: &DetectJob) -> Result<Vec<SpeechSpan>, JobFailure>;
}

/// Why serving ended other than by a stop.
#[derive(Debug)]
pub enum ServeError {
    /// The host sent what is not a message, or the stream broke.
    Wire(WireError),
    /// An answer could not be written.
    Write(std::io::ErrorKind),
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServeError::Wire(error) => write!(formatter, "{error}"),
            ServeError::Write(kind) => write!(formatter, "worker answer: {kind}"),
        }
    }
}

impl std::error::Error for ServeError {}

/// Says ready, then answers jobs until the host says stop or leaves.
///
/// # Errors
///
/// A broken stream or a message that is not one: the worker then exits and is replaced.
pub fn serve(
    engine: &mut dyn Engine,
    input: &mut dyn Read,
    output: &mut dyn Write,
) -> Result<(), ServeError> {
    let ready = Message::Ready {
        engine: engine.kind().to_owned(),
        hears: engine.hears(),
        detects: engine.detects(),
    };
    send(output, &ready)?;
    // The worker's one endless loop: it ends when the host stops it or leaves.
    loop {
        let message = match read_message(input) {
            Ok(message) => message,
            Err(WireError::Closed) => return Ok(()),
            Err(error) => return Err(ServeError::Wire(error)),
        };
        let answer = match message {
            Message::Stop => return Ok(()),
            Message::Hear(job) => hear(engine, &job),
            Message::Detect(job) => detect(engine, &job),
            Message::Ready { .. }
            | Message::Heard { .. }
            | Message::Speech { .. }
            | Message::Failed { .. } => {
                return Err(ServeError::Wire(WireError::Closed));
            }
        };
        send(output, &answer)?;
    }
}

/// Answers a hear job.
fn hear(engine: &mut dyn Engine, job: &HearJob) -> Message {
    if job.pcm.is_empty() || !engine.hears() {
        return failed(job.id, JobFailure::Refused);
    }
    match engine.hear(job) {
        Ok((text, confidence)) => Message::Heard {
            id: job.id,
            text,
            confidence,
        },
        Err(reason) => failed(job.id, reason),
    }
}

/// Answers a detect job.
fn detect(engine: &mut dyn Engine, job: &DetectJob) -> Message {
    if job.pcm.is_empty() || !engine.detects() {
        return failed(job.id, JobFailure::Refused);
    }
    match engine.detect(job) {
        Ok(spans) => Message::Speech { id: job.id, spans },
        Err(reason) => failed(job.id, reason),
    }
}

/// A failure answer.
const fn failed(id: u64, reason: JobFailure) -> Message {
    Message::Failed { id, reason }
}

/// Writes one answer.
fn send(output: &mut dyn Write, message: &Message) -> Result<(), ServeError> {
    write_message(output, message).map_err(|error| ServeError::Write(error.kind()))
}
