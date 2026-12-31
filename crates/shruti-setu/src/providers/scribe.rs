//! A provider for ElevenLabs Speech to Text, batch (`POST {address}/v1/speech-to-text`,
//! multipart form, JSON answer).
//!
//! Each clip is sent as a WAV file with the model, the language forced (`language_code`), word
//! times asked for (`timestamps_granularity=word`), sound events left out of the text, and the
//! word list as key terms (`keyterms`, one field per term, cut to the provider's limit). The key
//! goes in the `xi-api-key` header. The request's budget is a hard deadline: connecting,
//! sending and reading all end by it. The service documents no idempotency header, so a request
//! key is not sent. No sound, word, text or key reaches a log, an error or a `Debug` form.

mod settings;
mod wire;

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use shruti_hear::{
    Diarized, HearFailure, Heard, HeardTimed, Recognise, Request, SoundFormat, refuse_empty,
};

use crate::failure::{failure_of_error, failure_of_response};
use crate::provider::Provider;
pub use settings::{
    SCRIBE_ACCEPTS, SCRIBE_ADDRESS, SCRIBE_KEYTERMS_DEFAULT, SCRIBE_KEYTERMS_MAX,
    SCRIBE_MODEL_DEFAULT, SCRIBE_NAME_DEFAULT, SCRIBE_PATH, ScribeSettings,
};
use wire::{SoundFile, heard_of, keyterms, language_code, multipart, wav};

/// Bytes of one sample in the WAV file sent.
const SAMPLE_BYTES: u64 = 2;

/// ElevenLabs Speech to Text (batch), as a Setu provider.
///
/// ```no_run
/// use shruti_hear::Secret;
/// use shruti_setu::providers::{ScribeProvider, ScribeSettings};
///
/// # fn main() -> Result<(), shruti_hear::HttpSetupError> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let provider = ScribeProvider::new(ScribeSettings::new(key).with_keyterms_max(50)?);
/// # let _provider = provider;
/// # Ok(())
/// # }
/// ```
pub struct ScribeProvider {
    settings: ScribeSettings,
    endpoint: String,
    agent: ureq::Agent,
}

impl ScribeProvider {
    /// A provider with these settings. Nothing is sent until the first clip.
    #[must_use]
    pub fn new(settings: ScribeSettings) -> ScribeProvider {
        ScribeProvider {
            endpoint: settings.endpoint(),
            agent: agent_for(settings.connect_timeout),
            settings,
        }
    }

    /// The settings.
    #[must_use]
    pub const fn settings(&self) -> &ScribeSettings {
        &self.settings
    }

    /// Hears one clip, with the word times the service gives.
    fn hear_timed(&self, request: &Request<'_>) -> Result<Diarized, HearFailure> {
        refuse_empty(request)?;
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(request.budget.0))
            .ok_or(HearFailure::Error)?;
        let language = language_code(request.language).ok_or(HearFailure::Refused)?;
        let sound_bytes = u64::try_from(request.sound.len())
            .ok()
            .and_then(|samples| samples.checked_mul(SAMPLE_BYTES))
            .ok_or(HearFailure::Refused)?;
        if sound_bytes > self.settings.sound_bytes_max {
            return Err(HearFailure::Refused);
        }
        let wav_bytes;
        let file = if let Some(ogg) = request.compressed_in(&self.settings.accepts) {
            // A Sankshep part's Ogg file, as the client's packets made it.
            SoundFile {
                name: "clip.ogg",
                content_type: "audio/ogg",
                bytes: ogg,
            }
        } else {
            wav_bytes = wav(request.sound, request.sample_rate).ok_or(HearFailure::Refused)?;
            SoundFile {
                name: "clip.wav",
                content_type: "audio/wav",
                bytes: &wav_bytes,
            }
        };
        let texts = self.texts(&language, request.words);
        let form = multipart(&texts, &file).ok_or(HearFailure::Error)?;
        self.send(&form, deadline)
    }

    /// The form's text fields: the model, the language, word times, no sound events, speakers
    /// when asked for, and the key terms.
    fn texts<'a>(&'a self, language: &'a str, words: &'a [String]) -> Vec<(&'a str, &'a str)> {
        let mut texts = vec![
            ("model_id", self.settings.model.as_str()),
            ("language_code", language),
            ("timestamps_granularity", "word"),
            ("tag_audio_events", "false"),
        ];
        if self.settings.diarize {
            texts.push(("diarize", "true"));
        }
        for term in keyterms(words, self.settings.keyterms_max) {
            texts.push(("keyterms", term));
        }
        texts
    }

    /// One exchange with the service, ended by the deadline.
    fn send(&self, form: &wire::Form, deadline: Instant) -> Result<Diarized, HearFailure> {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let connect = Duration::from_millis(self.settings.connect_timeout.0).min(left);
        let mut response = self
            .agent
            .post(&self.endpoint)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .header("Content-Type", &form.content_type)
            .header("Accept", "application/json")
            .header("xi-api-key", self.settings.key.reveal())
            .send(form.body.as_slice())
            .map_err(|error| failure_of_error(&error))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(failure_of_response(&response));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        let heard = heard_of(&body)?;
        Ok(if self.settings.diarize {
            heard
        } else {
            Diarized::new(heard.timed)
        })
    }
}

impl Recognise for ScribeProvider {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.hear_timed(request).map(|heard| heard.timed.heard)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        let _unsent = request_key;
        self.hear_timed(request).map(|heard| heard.timed)
    }

    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<Diarized, HearFailure> {
        let _unsent = request_key;
        self.hear_timed(request)
    }
}

impl Provider for ScribeProvider {
    fn name(&self) -> &str {
        &self.settings.name
    }

    fn keyterms_max(&self) -> usize {
        self.settings.keyterms_max
    }

    fn accepts(&self) -> &[SoundFormat] {
        &self.settings.accepts
    }
}

impl fmt::Debug for ScribeProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScribeProvider")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The cryptography of TLS: *ring*, which builds with a Rust toolchain and a C compiler alone.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The HTTP client: TLS by rustls on ring with the system's trusted roots, no redirect, no
/// proxy, statuses read here rather than turned into errors.
fn agent_for(connect_timeout: shruti_core::DurationMs) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(ring_provider()))
        .build();
    ureq::config::Config::builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .user_agent(concat!("shruti-setu/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_millis(connect_timeout.0)))
        .tls_config(tls)
        .build()
        .new_agent()
}
