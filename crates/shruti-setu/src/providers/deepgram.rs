//! Deepgram's pre-recorded transcription: `POST {address}?model=…&language=…`, the clip as a
//! WAV body, the key in `Authorization: Token …`, a JSON answer with the transcript, its
//! confidence and the time of each word.
//!
//! The language is always named and never detected. Key terms go as `keyterm`, repeated, to the
//! models that take them (the `nova-3` family), cut to the provider's limit. The request's
//! budget is a hard deadline: connecting, sending and reading all end by it. No sound, word,
//! text or key reaches a log, an error or a `Debug` form.

mod settings;
mod wire;

use std::fmt;
use std::time::{Duration, Instant};

use shruti_hear::{
    Diarized, HearFailure, Heard, HeardTimed, Recognise, Request, SoundFormat, refuse_empty,
};

pub use settings::{
    DEEPGRAM_ACCEPTS, DEEPGRAM_ADDRESS, DEEPGRAM_ANSWER_BYTES_DEFAULT, DEEPGRAM_ANSWER_BYTES_MAX,
    DEEPGRAM_CONNECT_DEFAULT_MS, DEEPGRAM_CONNECT_MAX_MS, DEEPGRAM_KEYTERM_CHARS_MAX,
    DEEPGRAM_KEYTERMS_MAX, DEEPGRAM_MODEL, DEEPGRAM_NAME, DeepgramSettings,
};

use crate::failure::{failure_of_error, failure_of_response};
use crate::provider::Provider;
use wire::{agent_for, heard_of, is_language, keyterms, wav};

/// Deepgram's pre-recorded transcription, as a Setu provider.
///
/// ```no_run
/// use shruti_hear::Secret;
/// use shruti_setu::providers::{DeepgramProvider, DeepgramSettings};
///
/// # fn main() -> Result<(), shruti_hear::HttpSetupError> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let provider = DeepgramProvider::new(DeepgramSettings::new(key).with_model("nova-3")?);
/// # let _unused = provider;
/// # Ok(())
/// # }
/// ```
pub struct DeepgramProvider {
    settings: DeepgramSettings,
    agent: ureq::Agent,
}

impl DeepgramProvider {
    /// A provider with these settings. Nothing is sent until the first clip.
    #[must_use]
    pub fn new(settings: DeepgramSettings) -> DeepgramProvider {
        DeepgramProvider {
            agent: agent_for(settings.connect_timeout_ms),
            settings,
        }
    }

    /// The settings.
    #[must_use]
    pub const fn settings(&self) -> &DeepgramSettings {
        &self.settings
    }

    /// Hears one clip: checks it, then makes one exchange ended by the budget.
    fn hear_timed(&self, request: &Request<'_>) -> Result<Diarized, HearFailure> {
        refuse_empty(request)?;
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(request.budget.0))
            .ok_or(HearFailure::Error)?;
        if !is_language(request.language) {
            return Err(HearFailure::Refused);
        }
        let wav_bytes;
        let body = if let Some(ogg) = request.compressed_in(&self.settings.accepts) {
            // A Sankshep part's Ogg file, as the client's packets made it.
            (ogg, "audio/ogg")
        } else {
            wav_bytes = wav(request.sound, request.sample_rate).ok_or(HearFailure::Refused)?;
            (wav_bytes.as_slice(), "audio/wav")
        };
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let mut response = self.post(request, body, left)?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(failure_of_response(&response));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        let heard = heard_of(&body)?;
        Ok(if self.settings.diarize_model.is_some() {
            heard
        } else {
            Diarized::new(heard.timed)
        })
    }

    /// Sends the clip's file (its bytes and MIME type), in the request's language with its key
    /// terms, with `left` to do it in; Deepgram's response, unread.
    fn post(
        &self,
        request: &Request<'_>,
        (file, content_type): (&[u8], &str),
        left: Duration,
    ) -> Result<ureq::http::Response<ureq::Body>, HearFailure> {
        let count = self.settings.keyterms_sent();
        let terms = keyterms(request.words, count, DEEPGRAM_KEYTERM_CHARS_MAX);
        let connect = Duration::from_millis(self.settings.connect_timeout_ms).min(left);
        let smart_format = if self.settings.smart_format {
            "true"
        } else {
            "false"
        };
        let mut builder = self
            .agent
            .post(&self.settings.address)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .query("model", &self.settings.model)
            .query("language", request.language)
            .query("smart_format", smart_format);
        if let Some(model) = &self.settings.diarize_model {
            builder = builder.query("diarize_model", model);
        }
        for term in &terms {
            builder = builder.query("keyterm", term);
        }
        builder
            .header(
                "Authorization",
                format!("Token {}", self.settings.key.reveal()),
            )
            .header("Content-Type", content_type)
            .header("Accept", "application/json")
            .send(file)
            .map_err(|error| failure_of_error(&error))
    }
}

impl Recognise for DeepgramProvider {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.hear_timed(request).map(|heard| heard.timed.heard)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        let _unused = request_key;
        self.hear_timed(request).map(|heard| heard.timed)
    }

    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<Diarized, HearFailure> {
        let _unused = request_key;
        self.hear_timed(request)
    }
}

impl Provider for DeepgramProvider {
    fn name(&self) -> &str {
        &self.settings.name
    }

    fn keyterms_max(&self) -> usize {
        self.settings.keyterms_sent()
    }

    fn accepts(&self) -> &[SoundFormat] {
        &self.settings.accepts
    }
}

impl fmt::Debug for DeepgramProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeepgramProvider")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}
