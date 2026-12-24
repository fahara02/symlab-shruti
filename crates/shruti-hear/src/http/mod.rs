//! A recogniser on a server, reached over HTTP: the Whisper-style transcription interface
//! (`POST {address}/v1/audio/transcriptions`, multipart form, JSON answer) served by hosted
//! OpenAI-compatible interfaces, whisper.cpp's server, faster-whisper servers and others.
//!
//! The request's budget is a hard deadline: connecting, sending and reading all end by it. The
//! clip is sent as a WAV file made from its samples; the language is always named, so the server
//! never guesses one. No sound, word, text or key reaches a log, an error or a `Debug` form.

mod answer;
mod form;
mod settings;

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use settings::{
    ANSWER_BYTES_DEFAULT, CONNECT_TIMEOUT_DEFAULT_MS, HttpSettings, HttpSetupError,
    PROMPT_CHARS_DEFAULT, SOUND_BYTES_DEFAULT, Secret, TRANSCRIPTIONS_PATH,
};

use crate::recognise::{HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty};
use answer::{failure_of_error, failure_of_status, heard_of};
use form::{Fields, Format, form, language_code, prompt, wav};

/// Bytes of one sample in the WAV file sent.
const SAMPLE_BYTES: u64 = 2;

/// A recogniser on a server that speaks the Whisper-style transcription interface.
///
/// ```no_run
/// use shruti_hear::{HttpRecogniser, HttpSettings, Secret};
///
/// # fn main() -> Result<(), shruti_hear::HttpSetupError> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let settings = HttpSettings::new("https://speech.example", "whisper-1")?
///     .with_key(key)
///     .with_word_times(true);
/// let mut recogniser = HttpRecogniser::new(settings)?;
/// recogniser.set_dictation_id(Some("dictation-0001"))?;
/// # Ok(())
/// # }
/// ```
pub struct HttpRecogniser {
    settings: HttpSettings,
    endpoint: String,
    agent: ureq::Agent,
    dictation_id: Option<String>,
    plain_only: bool,
}

impl HttpRecogniser {
    /// A recogniser with these settings. Nothing is sent until the first clip.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::PlainHttp`] when the settings send plain `http://` to another computer
    /// without allowing it.
    pub fn new(settings: HttpSettings) -> Result<HttpRecogniser, HttpSetupError> {
        settings.check_plain()?;
        Ok(HttpRecogniser {
            endpoint: settings.endpoint(),
            agent: agent_for(&settings),
            settings,
            dictation_id: None,
            plain_only: false,
        })
    }

    /// The host's id of the dictation now heard. With one set, each hearing sends
    /// `Idempotency-Key: <id>-<request key>`, so a request made again after a crash is known to
    /// the server; `None` sends no such header.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadDictationId`]; the id before stays.
    pub fn set_dictation_id(&mut self, id: Option<&str>) -> Result<(), HttpSetupError> {
        self.dictation_id = id.map(settings::checked_dictation_id).transpose()?;
        Ok(())
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &HttpSettings {
        &self.settings
    }

    /// Hears one clip, with the key of its wish when there is one.
    fn hear_with(
        &mut self,
        request: &Request<'_>,
        request_key: Option<u64>,
    ) -> Result<HeardTimed, HearFailure> {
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
        let wav = wav(request.sound, request.sample_rate).ok_or(HearFailure::Refused)?;
        let call = Call {
            language: &language,
            prompt: &prompt(request.words, self.settings.prompt_chars_max),
            wav: &wav,
            request_key: request_key.and_then(|key| self.idempotency_key(key)),
            deadline,
        };
        self.send_with_fallback(&call)
    }

    /// Asks for `verbose_json`, and for plain `json` when the server refuses it; a server that
    /// took only `json` is asked for it from then on.
    fn send_with_fallback(&mut self, call: &Call<'_>) -> Result<HeardTimed, HearFailure> {
        if self.plain_only {
            return self.send(call, Format::Plain);
        }
        let verbose = Format::Verbose {
            word_times: self.settings.word_times,
        };
        match self.send(call, verbose) {
            Err(HearFailure::Refused) => {
                let heard = self.send(call, Format::Plain)?;
                self.plain_only = true;
                Ok(heard)
            }
            answer => answer,
        }
    }

    /// One exchange with the server, ended by the call's deadline.
    fn send(&self, call: &Call<'_>, format: Format) -> Result<HeardTimed, HearFailure> {
        let left = call
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let fields = Fields {
            model: &self.settings.model,
            language: call.language,
            prompt: call.prompt,
            format,
        };
        let made = form(&fields, call.wav).ok_or(HearFailure::Error)?;
        let connect = Duration::from_millis(self.settings.connect_timeout.0).min(left);
        let mut builder = self
            .agent
            .post(&self.endpoint)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .header("Content-Type", &made.content_type)
            .header("Accept", "application/json");
        for (name, value) in self.headers(call, format) {
            builder = builder.header(name, value);
        }
        let mut response = builder
            .send(made.body.as_slice())
            .map_err(|error| failure_of_error(&error))?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(failure_of_status(status));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        heard_of(&body)
    }

    /// The key, the extra headers and the idempotency key of one exchange. A plain `json`
    /// request is another request, so its idempotency key differs.
    fn headers(&self, call: &Call<'_>, format: Format) -> Vec<(String, String)> {
        let mut headers = Vec::with_capacity(self.settings.headers.len().saturating_add(2));
        if let Some(key) = &self.settings.key {
            headers.push((
                "Authorization".to_owned(),
                format!("Bearer {}", key.reveal()),
            ));
        }
        for (name, value) in &self.settings.headers {
            headers.push((name.clone(), value.reveal().to_owned()));
        }
        if let Some(key) = &call.request_key {
            let value = match format {
                Format::Verbose { .. } => key.clone(),
                Format::Plain => format!("{key}-json"),
            };
            headers.push(("Idempotency-Key".to_owned(), value));
        }
        headers
    }

    /// The idempotency key of a request key, when the host set a dictation id.
    fn idempotency_key(&self, request_key: u64) -> Option<String> {
        self.dictation_id
            .as_ref()
            .map(|id| format!("{id}-{request_key:016x}"))
    }
}

impl Recognise for HttpRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.hear_with(request, None).map(|timed| timed.heard)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        self.hear_with(request, Some(request_key))
    }
}

impl fmt::Debug for HttpRecogniser {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpRecogniser")
            .field("settings", &self.settings)
            .field("dictation_id", &self.dictation_id.is_some())
            .field("plain_only", &self.plain_only)
            .finish_non_exhaustive()
    }
}

/// What one hearing sends, whatever the format asked for.
struct Call<'a> {
    language: &'a str,
    prompt: &'a str,
    wav: &'a [u8],
    request_key: Option<String>,
    deadline: Instant,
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
fn agent_for(settings: &HttpSettings) -> ureq::Agent {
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
        .user_agent(concat!("shruti-hear/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_millis(settings.connect_timeout.0)))
        .tls_config(tls)
        .build()
        .new_agent()
}
