//! Soniox real-time recognition over its WebSocket (`/transcribe-websocket`).
//!
//! The key goes in the `Authorization: Bearer` header. The first message is the configuration:
//! the model, raw 16-bit little-endian PCM at the stream's rate, one channel, the language as
//! its only hint (strict), and the key terms as `context.terms`. Sound goes as binary frames;
//! the service answers tokens marked `is_final` or not. An empty text frame ends the sound; the
//! service answers its last tokens and `finished: true`.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use shruti_core::SampleRate;
use shruti_hear::{HearFailure, Secret};
use tungstenite::Message;

use crate::socket::{
    self, Dial, STREAM_CONNECT_DEFAULT_MS, STREAM_QUEUE_DEFAULT, StreamSetupError, Wire,
};
use crate::stream::{Event, LiveStream, LiveWords, Streamer};

/// The service's real-time address.
pub const SONIOX_ADDRESS: &str = "wss://stt-rt.soniox.com/transcribe-websocket";
/// The real-time model, by default.
pub const SONIOX_MODEL: &str = "stt-rt-v6";
/// The most key terms sent.
pub const SONIOX_TERMS_MAX: usize = 500;
/// Tokens that mark an end rather than say a word.
const MARKS: [&str; 2] = ["<end>", "<fin>"];

/// Everything a [`Soniox`] streamer needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SonioxSettings {
    address: String,
    model: String,
    key: Secret,
    connect_timeout_ms: u64,
    queue: usize,
}

impl SonioxSettings {
    /// The service's own address and model, with `key`.
    #[must_use]
    pub fn new(key: Secret) -> SonioxSettings {
        SonioxSettings {
            address: SONIOX_ADDRESS.to_owned(),
            model: SONIOX_MODEL.to_owned(),
            key,
            connect_timeout_ms: STREAM_CONNECT_DEFAULT_MS,
            queue: STREAM_QUEUE_DEFAULT,
        }
    }

    /// Another address: `wss://`, or `ws://` to this computer (a test's server).
    ///
    /// # Errors
    ///
    /// [`StreamSetupError::BadAddress`] or [`StreamSetupError::PlainSocket`].
    pub fn with_address(mut self, address: &str) -> Result<Self, StreamSetupError> {
        self.address = socket::checked_address(address)?;
        Ok(self)
    }

    /// Another model.
    ///
    /// # Errors
    ///
    /// [`StreamSetupError::BadModel`] for an empty name or one with a control character.
    pub fn with_model(mut self, model: &str) -> Result<Self, StreamSetupError> {
        if model.is_empty() || model.chars().any(char::is_control) {
            return Err(StreamSetupError::BadModel);
        }
        model.clone_into(&mut self.model);
        Ok(self)
    }

    /// Chunks of sound queued before sound is dropped from the live pass (at least 1).
    #[must_use]
    pub const fn with_queue(mut self, chunks: usize) -> Self {
        self.queue = chunks;
        self
    }

    /// How long connecting may take.
    #[must_use]
    pub const fn with_connect_timeout(mut self, ms: u64) -> Self {
        self.connect_timeout_ms = ms;
        self
    }
}

/// Soniox real-time recognition, a streamer.
pub struct Soniox {
    settings: SonioxSettings,
    tls: Arc<rustls::ClientConfig>,
}

impl std::fmt::Debug for Soniox {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Soniox")
            .field("model", &self.settings.model)
            .finish_non_exhaustive()
    }
}

impl Soniox {
    /// A streamer with these settings. Nothing is sent until a stream opens.
    ///
    /// # Errors
    ///
    /// [`StreamSetupError::Tls`] when the system's trusted roots cannot be read.
    pub fn new(settings: SonioxSettings) -> Result<Soniox, StreamSetupError> {
        Ok(Soniox {
            tls: socket::tls_config()?,
            settings,
        })
    }
}

impl Streamer for Soniox {
    fn open(
        &mut self,
        language: &str,
        sample_rate: SampleRate,
        words: &[String],
    ) -> Result<Box<dyn LiveStream>, HearFailure> {
        let code = socket::language_code(language).ok_or(HearFailure::Refused)?;
        if sample_rate.0 == 0 {
            return Err(HearFailure::Refused);
        }
        let terms: Vec<&str> = words
            .iter()
            .map(|word| word.trim())
            .filter(|word| !word.is_empty())
            .take(SONIOX_TERMS_MAX)
            .collect();
        let mut config = json!({
            "model": self.settings.model,
            "audio_format": "pcm_s16le",
            "sample_rate": sample_rate.0,
            "num_channels": 1,
            "language_hints": [code],
            "language_hints_strict": true,
        });
        if !terms.is_empty()
            && let Some(fields) = config.as_object_mut()
        {
            let _old = fields.insert("context".to_owned(), json!({ "terms": terms }));
        }
        let bearer = format!("Bearer {}", self.settings.key.reveal());
        let dial = Dial {
            url: self.settings.address.clone(),
            headers: vec![("Authorization".to_owned(), bearer)],
            tls: Arc::clone(&self.tls),
            connect_timeout: Duration::from_millis(self.settings.connect_timeout_ms),
            queue: self.settings.queue,
            samples_max: usize::try_from(sample_rate.0).unwrap_or(16_000),
        };
        socket::open(dial, Box::new(SonioxWire(Some(config.to_string()))))
    }

    fn name(&self) -> &str {
        "soniox"
    }
}

/// What a Soniox session keeps: its configuration, until sent.
struct SonioxWire(Option<String>);

impl Wire for SonioxWire {
    fn opening(&mut self) -> Option<Message> {
        self.0.take().map(Message::text)
    }

    fn audio(&mut self, sound: &[i16]) -> Vec<Message> {
        let bytes: Vec<u8> = sound
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        vec![Message::binary(bytes)]
    }

    fn finish(&mut self) -> (Message, bool) {
        (Message::text(String::new()), false)
    }

    fn keepalive(&mut self) -> Option<Message> {
        Some(Message::text(json!({ "type": "keepalive" }).to_string()))
    }

    fn heard(&mut self, text: &str) -> Vec<Event> {
        let Ok(answer) = serde_json::from_str::<Value>(text) else {
            return vec![Event::Failed(HearFailure::Broken)];
        };
        if let Some(code) = answer.get("error_code") {
            let status = code.as_u64().and_then(|code| u16::try_from(code).ok());
            return vec![Event::Failed(
                status.map_or(HearFailure::Error, socket::failure_of_status),
            )];
        }
        let tokens = answer.get("tokens").and_then(Value::as_array);
        let mut events = vec![Event::Words(words_of(tokens.map_or(&[], Vec::as_slice)))];
        if answer.get("finished").and_then(Value::as_bool) == Some(true) {
            events.push(Event::Finished);
        }
        events
    }
}

/// The words of one answer's tokens: the final ones joined, then the provisional tail.
fn words_of(tokens: &[Value]) -> Vec<LiveWords> {
    let mut settled = LiveWords::default();
    let mut moving = LiveWords::moving("");
    for token in tokens {
        let text = token.get("text").and_then(Value::as_str).unwrap_or("");
        if text.is_empty() || MARKS.contains(&text) {
            continue;
        }
        let is_final = token.get("is_final").and_then(Value::as_bool) == Some(true);
        let words = if is_final { &mut settled } else { &mut moving };
        if words.text.is_empty() {
            words.start_ms = token.get("start_ms").and_then(Value::as_u64);
        }
        words.text.push_str(text);
        words.end_ms = token.get("end_ms").and_then(Value::as_u64).or(words.end_ms);
    }
    if settled.text.is_empty() {
        vec![moving]
    } else {
        vec![settled, moving]
    }
}
