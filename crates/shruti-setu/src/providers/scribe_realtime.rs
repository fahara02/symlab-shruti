//! ElevenLabs Scribe Realtime over its WebSocket (`/v1/speech-to-text/realtime`).
//!
//! The key goes in the `xi-api-key` header; the model, the forced language, the audio format,
//! the commit strategy and the key terms go in the query. Sound goes as `input_audio_chunk`
//! messages of base64 PCM; the service answers `partial_transcript` (the uncommitted tail,
//! replaced each time) and `committed_transcript` (final). The end of the sound is an empty
//! chunk with `commit: true`, answered by the last committed transcript.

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

/// The service's realtime address.
pub const SCRIBE_REALTIME_ADDRESS: &str = "wss://api.elevenlabs.io/v1/speech-to-text/realtime";
/// The realtime model, by default.
pub const SCRIBE_REALTIME_MODEL: &str = "scribe_v2_realtime";
/// The most key terms a realtime session takes.
pub const SCRIBE_REALTIME_KEYTERMS_MAX: usize = 50;
/// The most characters of one key term a realtime session takes; longer terms are not sent.
pub const SCRIBE_REALTIME_KEYTERM_CHARS_MAX: usize = 20;
/// The sample rates the service takes as raw PCM.
const RATES: [u32; 6] = [8_000, 16_000, 22_050, 24_000, 44_100, 48_000];

/// When the service makes words final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommitStrategy {
    /// Only when asked: at the end of the sound.
    Manual,
    /// At each pause the service's voice detection hears.
    Vad,
}

impl CommitStrategy {
    /// The name the query gives it.
    const fn name(self) -> &'static str {
        match self {
            CommitStrategy::Manual => "manual",
            CommitStrategy::Vad => "vad",
        }
    }
}

/// Everything a [`ScribeRealtime`] needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScribeRealtimeSettings {
    address: String,
    model: String,
    key: Secret,
    commit: CommitStrategy,
    connect_timeout_ms: u64,
    queue: usize,
}

impl ScribeRealtimeSettings {
    /// The service's own address and model, committing at pauses, with `key`.
    #[must_use]
    pub fn new(key: Secret) -> ScribeRealtimeSettings {
        ScribeRealtimeSettings {
            address: SCRIBE_REALTIME_ADDRESS.to_owned(),
            model: SCRIBE_REALTIME_MODEL.to_owned(),
            key,
            commit: CommitStrategy::Vad,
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
    /// [`StreamSetupError::BadModel`] for an empty name or one not of letters, digits, `_`,
    /// `-` and `.`.
    pub fn with_model(mut self, model: &str) -> Result<Self, StreamSetupError> {
        let plain = model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
        if model.is_empty() || !plain {
            return Err(StreamSetupError::BadModel);
        }
        model.clone_into(&mut self.model);
        Ok(self)
    }

    /// Another commit strategy.
    #[must_use]
    pub const fn with_commit(mut self, commit: CommitStrategy) -> Self {
        self.commit = commit;
        self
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

/// ElevenLabs Scribe Realtime, a streamer.
pub struct ScribeRealtime {
    settings: ScribeRealtimeSettings,
    tls: Arc<rustls::ClientConfig>,
}

impl std::fmt::Debug for ScribeRealtime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScribeRealtime")
            .field("model", &self.settings.model)
            .field("commit", &self.settings.commit)
            .finish_non_exhaustive()
    }
}

impl ScribeRealtime {
    /// A streamer with these settings. Nothing is sent until a stream opens.
    ///
    /// # Errors
    ///
    /// [`StreamSetupError::Tls`] when the system's trusted roots cannot be read.
    pub fn new(settings: ScribeRealtimeSettings) -> Result<ScribeRealtime, StreamSetupError> {
        Ok(ScribeRealtime {
            tls: socket::tls_config()?,
            settings,
        })
    }

    /// The address of one session: the model, language, format, commit and key terms.
    fn url(&self, language: &str, rate: u32, words: &[String]) -> String {
        let format = format!("pcm_{rate}");
        let mut pairs: Vec<(&str, &str)> = vec![
            ("model_id", &self.settings.model),
            ("language_code", language),
            ("audio_format", &format),
            ("commit_strategy", self.settings.commit.name()),
        ];
        let terms = words.iter().filter(|word| {
            let chars = word.trim().chars().count();
            chars > 0 && chars <= SCRIBE_REALTIME_KEYTERM_CHARS_MAX
        });
        for term in terms.take(SCRIBE_REALTIME_KEYTERMS_MAX) {
            pairs.push(("keyterms", term.trim()));
        }
        format!("{}?{}", self.settings.address, socket::query(&pairs))
    }
}

impl Streamer for ScribeRealtime {
    fn open(
        &mut self,
        language: &str,
        sample_rate: SampleRate,
        words: &[String],
    ) -> Result<Box<dyn LiveStream>, HearFailure> {
        let code = socket::language_code(language).ok_or(HearFailure::Refused)?;
        if !RATES.contains(&sample_rate.0) {
            return Err(HearFailure::Refused);
        }
        let half = sample_rate.0.checked_div(2).unwrap_or(8_000);
        let half_second = usize::try_from(half).unwrap_or(8_000);
        let dial = Dial {
            url: self.url(&code, sample_rate.0, words),
            headers: vec![(
                "xi-api-key".to_owned(),
                self.settings.key.reveal().to_owned(),
            )],
            tls: Arc::clone(&self.tls),
            connect_timeout: Duration::from_millis(self.settings.connect_timeout_ms),
            queue: self.settings.queue,
            samples_max: half_second,
        };
        let wire = ScribeWire {
            sample_rate: sample_rate.0,
            samples_max: half_second.max(1),
            said_any: false,
            pending: false,
            finishing: false,
        };
        socket::open(dial, Box::new(wire))
    }

    fn name(&self) -> &str {
        "scribe-realtime"
    }
}

/// What a Scribe Realtime session keeps.
struct ScribeWire {
    sample_rate: u32,
    samples_max: usize,
    /// Some words were final: later ones are spaced from them.
    said_any: bool,
    /// A partial transcript waits for its commit.
    pending: bool,
    /// The end of the sound was sent.
    finishing: bool,
}

impl ScribeWire {
    /// One `input_audio_chunk` message.
    fn chunk(&self, sound: &[i16], commit: bool) -> Message {
        let bytes: Vec<u8> = sound
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let message = json!({
            "message_type": "input_audio_chunk",
            "audio_base_64": data_encoding::BASE64.encode(&bytes),
            "commit": commit,
            "sample_rate": self.sample_rate,
        });
        Message::text(message.to_string())
    }

    /// The text of a transcript, spaced from the final words before it.
    fn spaced(&self, text: &str) -> String {
        let text = text.trim();
        if self.said_any && !text.is_empty() {
            format!(" {text}")
        } else {
            text.to_owned()
        }
    }

    /// What a committed transcript says.
    fn committed(&mut self, text: &str) -> Vec<Event> {
        let mut words = Vec::with_capacity(2);
        let spaced = self.spaced(text);
        if !spaced.is_empty() {
            words.push(LiveWords::settled(&spaced));
            self.said_any = true;
        }
        words.push(LiveWords::moving(""));
        self.pending = false;
        let mut events = vec![Event::Words(words)];
        if self.finishing {
            events.push(Event::Finished);
        }
        events
    }
}

impl Wire for ScribeWire {
    fn opening(&mut self) -> Option<Message> {
        None
    }

    fn audio(&mut self, sound: &[i16]) -> Vec<Message> {
        sound
            .chunks(self.samples_max)
            .map(|part| self.chunk(part, false))
            .collect()
    }

    fn finish(&mut self) -> (Message, bool) {
        self.finishing = true;
        (self.chunk(&[], true), !self.pending)
    }

    fn keepalive(&mut self) -> Option<Message> {
        None
    }

    fn heard(&mut self, text: &str) -> Vec<Event> {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            return vec![Event::Failed(HearFailure::Broken)];
        };
        let kind = message
            .get("message_type")
            .and_then(Value::as_str)
            .unwrap_or("");
        let said = message.get("text").and_then(Value::as_str).unwrap_or("");
        match kind {
            "partial_transcript" => {
                self.pending = !said.trim().is_empty();
                vec![Event::Words(vec![LiveWords::moving(&self.spaced(said))])]
            }
            "committed_transcript" => self.committed(said),
            other => failure_of_kind(other)
                .map(|why| vec![Event::Failed(why)])
                .unwrap_or_default(),
        }
    }
}

/// The failure an error message of the service stands for; `None` for any other message. A
/// key or account the service does not take is `Auth`, a quota or rate used up is `Quota`.
fn failure_of_kind(kind: &str) -> Option<HearFailure> {
    match kind {
        "auth_error" | "unaccepted_terms" => Some(HearFailure::Auth { status: None }),
        "quota_exceeded" | "rate_limited" | "resource_exhausted" => Some(HearFailure::Quota {
            status: None,
            retry_after_s: None,
        }),
        "queue_overflow" | "session_time_limit_exceeded" => Some(HearFailure::Unavailable),
        "input_error"
        | "invalid_request"
        | "chunk_size_exceeded"
        | "insufficient_audio_activity" => Some(HearFailure::Refused),
        "error" | "transcriber_error" => Some(HearFailure::Error),
        _ => None,
    }
}
