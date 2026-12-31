//! OpenRouter: one key, many models. Two ways to hear a clip:
//!
//! - [`Mode::Chat`]: `POST {address}/chat/completions` to a model that takes sound (a Gemini
//!   audio model, for instance), the clip as an `input_audio` part (base64 WAV) beside a fixed
//!   instruction: transcribe verbatim in the named language, write only the transcript,
//!   translate nothing, with the key terms as spelling hints. Temperature 0. The text is
//!   `choices[0].message.content`, with only surrounding whitespace and quotation marks taken
//!   off; an empty one is a broken answer. A model's commentary cannot be told from speech
//!   reliably, so none is guessed at.
//! - [`Mode::Transcription`]: `POST {address}/audio/transcriptions` to a speech-to-text model
//!   (ElevenLabs Scribe, Whisper and others), the clip as `input_audio`, the language's code,
//!   the key terms as `keyterms`. Temperature 0. An empty `text` is nothing said.
//!
//! Neither gives word times. OpenRouter documents no idempotency header, so a request key is
//! not sent. The clip's budget is a hard deadline. No sound, word, text or key reaches a log,
//! an error or a `Debug` form.

mod answer;
mod body;
mod settings;

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use shruti_hear::{HearFailure, Heard, Recognise, Request, refuse_empty};

use crate::failure::{failure_of_error, failure_of_response};
use crate::provider::Provider;
use answer::{chat_text, transcription_text};
use body::{Language, chat_body, instruction, keyterms, transcription_body, wav};
pub use settings::{
    CHAT_PATH, KEYTERM_CHARS_MAX, KEYTERMS_DEFAULT, Mode, OPENROUTER_ADDRESS, OpenRouterSettings,
    OpenRouterSetupError, TRANSCRIPTIONS_PATH,
};

/// Bytes of one sample in the WAV file sent.
const SAMPLE_BYTES: u64 = 2;

/// A recognition service reached through OpenRouter.
///
/// ```no_run
/// use shruti_hear::Secret;
/// use shruti_setu::providers::openrouter::{Mode, OpenRouterProvider, OpenRouterSettings};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let model = "elevenlabs/scribe-v2";
/// let settings = OpenRouterSettings::new("scribe-openrouter", model, Mode::Transcription, key)?;
/// let provider = OpenRouterProvider::new(settings);
/// # let _unused = provider;
/// # Ok(())
/// # }
/// ```
pub struct OpenRouterProvider {
    settings: OpenRouterSettings,
    endpoint: String,
    agent: ureq::Agent,
}

impl OpenRouterProvider {
    /// A provider with these settings. Nothing is sent until the first clip.
    #[must_use]
    pub fn new(settings: OpenRouterSettings) -> OpenRouterProvider {
        OpenRouterProvider {
            endpoint: settings.endpoint(),
            agent: agent_for(settings.connect_timeout_ms),
            settings,
        }
    }

    /// The settings.
    #[must_use]
    pub const fn settings(&self) -> &OpenRouterSettings {
        &self.settings
    }

    /// The body for this clip, after the checks that need no server.
    fn body_for(&self, request: &Request<'_>) -> Result<Vec<u8>, HearFailure> {
        let language = Language::of(request.language).ok_or(HearFailure::Refused)?;
        let sound_bytes = u64::try_from(request.sound.len())
            .ok()
            .and_then(|samples| samples.checked_mul(SAMPLE_BYTES))
            .ok_or(HearFailure::Refused)?;
        if sound_bytes > self.settings.sound_bytes_max {
            return Err(HearFailure::Refused);
        }
        let wav = wav(request.sound, request.sample_rate).ok_or(HearFailure::Refused)?;
        let terms = keyterms(request.words, self.settings.keyterms_max);
        let model = &self.settings.model;
        Ok(match self.settings.mode {
            Mode::Chat => chat_body(model, &instruction(&language, &terms), &wav),
            Mode::Transcription => transcription_body(model, &language, &terms, &wav),
        })
    }

    /// One exchange, ended by `deadline`: the text heard.
    fn send(&self, body: &[u8], deadline: Instant) -> Result<String, HearFailure> {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let connect = Duration::from_millis(self.settings.connect_timeout_ms).min(left);
        let mut builder = self
            .agent
            .post(&self.endpoint)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .header("Content-Type", "application/json")
            .header("Accept", "application/json");
        for (name, value) in self.headers() {
            builder = builder.header(name, value);
        }
        let mut response = builder
            .send(body)
            .map_err(|error| failure_of_error(&error))?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(failure_of_response(&response));
        }
        let answer = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        match self.settings.mode {
            Mode::Chat => chat_text(&answer),
            Mode::Transcription => transcription_text(&answer),
        }
    }

    /// The key and the application's headers.
    fn headers(&self) -> Vec<(&'static str, String)> {
        let bearer = format!("Bearer {}", self.settings.key.reveal());
        let mut headers = vec![("Authorization", bearer)];
        if let Some(referer) = &self.settings.referer {
            headers.push(("HTTP-Referer", referer.clone()));
        }
        if let Some(title) = &self.settings.title {
            headers.push(("X-Title", title.clone()));
        }
        headers
    }
}

impl Recognise for OpenRouterProvider {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        refuse_empty(request)?;
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(request.budget.0))
            .ok_or(HearFailure::Error)?;
        let body = self.body_for(request)?;
        let text = self.send(&body, deadline)?;
        Ok(Heard {
            text: shruti_core::Spoken::new(text),
            confidence: None,
        })
    }
}

impl Provider for OpenRouterProvider {
    fn name(&self) -> &str {
        &self.settings.name
    }

    fn keyterms_max(&self) -> usize {
        self.settings.keyterms_max
    }
}

impl fmt::Debug for OpenRouterProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenRouterProvider")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The cryptography of TLS: *ring*, which builds with a Rust toolchain and a C compiler alone.
/// rustls marks it deprecated for its want of post-quantum key exchange; classical TLS 1.2 and
/// 1.3 are unchanged.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The HTTP client: TLS by rustls on ring with the system's trusted roots, no redirect, no
/// proxy, statuses read here rather than turned into errors.
fn agent_for(connect_timeout_ms: u64) -> ureq::Agent {
    let provider = Arc::new(ring_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::config::Config::builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .user_agent(concat!("shruti-setu/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_millis(connect_timeout_ms)))
        .tls_config(tls)
        .build()
        .new_agent()
}
