//! A recogniser on a server, reached over HTTP: the Whisper-style transcription interface
//! (`POST {address}/v1/audio/transcriptions`, multipart form, JSON answer) served by hosted
//! OpenAI-compatible interfaces, whisper.cpp's server, faster-whisper servers and others.
//!
//! The request's budget is a hard deadline: connecting, sending and reading all end by it. The
//! clip is sent as a WAV file made from its samples; the language is always named, so the server
//! never guesses one. No sound, word, text or key reaches a log, an error or a `Debug` form.

mod answer;
mod form;
mod json;
mod settings;

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use json::{
    AnswerPaths, Body, Field, HttpJsonRecogniser, HttpJsonSettings, Sent, WORD_LIST_DEFAULT,
    WORD_LIST_MAX,
};
pub use settings::{
    ANSWER_BYTES_DEFAULT, ANSWER_BYTES_MAX, CONNECT_TIMEOUT_DEFAULT_MS, CONNECT_TIMEOUT_MAX_MS,
    HttpSettings, HttpSetupError, PROMPT_CHARS_DEFAULT, PROMPT_CHARS_MAX, SOUND_BYTES_DEFAULT,
    SOUND_BYTES_MAX, Secret, TRANSCRIPTIONS_PATH,
};

use crate::recognise::{HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty};
use answer::{failure_of_error, failure_of_response, heard_of};
use form::{Fields, Format, form, language_code, prompt, wav};

/// Gives the W3C `traceparent` header value for the next hearing, or `None` for no header: the
/// host's tracing, asked at every hearing (see [`HttpRecogniser::set_trace`]).
pub type TraceSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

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
    trace: Option<TraceSource>,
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
            agent: agent_for(settings.connect_timeout),
            settings,
            dictation_id: None,
            plain_only: false,
            trace: None,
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

    /// Where each hearing's `traceparent` header comes from (W3C trace context), so the server's
    /// own traces join the host's; `None` (the default) sends none. A value that is not a
    /// version-00 `traceparent` (55 characters of lowercase hexadecimal and dashes) is not sent.
    pub fn set_trace(&mut self, trace: Option<TraceSource>) {
        self.trace = trace;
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

    /// Asks for `verbose_json`, and for plain `json` only when the server refused it with a
    /// status that refuses a field (400, 415, 422) and a body that names the response format;
    /// a server that then took `json` is asked for it from then on. Any other refusal, such as
    /// 413 for a clip too large, is `Refused` at once: the clip is never sent again.
    fn send_with_fallback(&mut self, call: &Call<'_>) -> Result<HeardTimed, HearFailure> {
        if self.plain_only {
            return self.send(call, Format::Plain).map_err(Miss::failure);
        }
        let verbose = Format::Verbose {
            word_times: self.settings.word_times,
        };
        match self.send(call, verbose) {
            Err(Miss::Format) => {
                let heard = self.send(call, Format::Plain).map_err(Miss::failure)?;
                self.plain_only = true;
                Ok(heard)
            }
            answer => answer.map_err(Miss::failure),
        }
    }

    /// One exchange with the server, ended by the call's deadline.
    fn send(&self, call: &Call<'_>, format: Format) -> Result<HeardTimed, Miss> {
        let left = call
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let mut response = self.post(call, format, left)?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            if names_format(&mut response, status, format) {
                return Err(Miss::Format);
            }
            return Err(failure_of_response(&response).into());
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        heard_of(&body).map_err(Miss::from)
    }

    /// Sends the form for `format`, with `left` to do it in; the server's response, unread.
    fn post(
        &self,
        call: &Call<'_>,
        format: Format,
        left: Duration,
    ) -> Result<ureq::http::Response<ureq::Body>, HearFailure> {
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
        builder
            .send(made.body.as_slice())
            .map_err(|error| failure_of_error(&error))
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
        let trace = self.trace.as_ref().and_then(|source| source());
        if let Some(trace) = trace.filter(|trace| is_traceparent(trace)) {
            headers.push(("traceparent".to_owned(), trace));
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

/// A version-00 `traceparent` as the W3C trace context writes it.
fn is_traceparent(value: &str) -> bool {
    value.len() == 55
        && value.starts_with("00-")
        && value.bytes().enumerate().all(|(at, byte)| match at {
            2 | 35 | 52 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte),
        })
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

/// Why one exchange gave no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Miss {
    /// It failed.
    Failed(HearFailure),
    /// The server refused the `verbose_json` response format by name.
    Format,
}

impl Miss {
    /// The failure it stands for, where no other format is tried: a refusal of the format is a
    /// refusal of the request.
    const fn failure(self) -> HearFailure {
        match self {
            Miss::Failed(failure) => failure,
            Miss::Format => HearFailure::Refused,
        }
    }
}

impl From<HearFailure> for Miss {
    fn from(failure: HearFailure) -> Miss {
        Miss::Failed(failure)
    }
}

/// Statuses with which a server refuses a field of the form.
const FIELD_REFUSALS: [u16; 3] = [400, 415, 422];

/// Bytes of a refusal read to see whether it names the response format.
const REFUSAL_BYTES_MAX: u64 = 16_384;

/// Words with which a refusal names the response format.
const FORMAT_NAMES: [&str; 3] = ["response_format", "response format", "verbose_json"];

/// True when a `verbose_json` request was refused with a status that refuses a field and a body
/// that names the response format. The body is read up to a bound, and not kept.
fn names_format(
    response: &mut ureq::http::Response<ureq::Body>,
    status: u16,
    format: Format,
) -> bool {
    if !matches!(format, Format::Verbose { .. }) || !FIELD_REFUSALS.contains(&status) {
        return false;
    }
    let Ok(body) = response
        .body_mut()
        .with_config()
        .limit(REFUSAL_BYTES_MAX)
        .read_to_vec()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&body).to_lowercase();
    FORMAT_NAMES.iter().any(|name| text.contains(name))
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
pub(crate) fn agent_for(connect_timeout: shruti_core::DurationMs) -> ureq::Agent {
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
        .timeout_connect(Some(Duration::from_millis(connect_timeout.0)))
        .tls_config(tls)
        .build()
        .new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> Call<'static> {
        Call {
            language: "en",
            prompt: "",
            wav: &[],
            request_key: None,
            deadline: Instant::now(),
        }
    }

    // covers: REQ-NADI-008
    #[test]
    fn a_hearing_sends_the_hosts_traceparent_and_never_a_malformed_one() {
        let settings = HttpSettings::new("https://speech.example", "whisper-1").unwrap();
        let mut recogniser = HttpRecogniser::new(settings).unwrap();
        let traced = |headers: Vec<(String, String)>| {
            headers
                .into_iter()
                .find(|(name, _)| name == "traceparent")
                .map(|(_, value)| value)
        };
        let format = Format::Plain;
        assert_eq!(
            traced(recogniser.headers(&call(), format)),
            None,
            "none by default"
        );
        let good = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
        recogniser.set_trace(Some(Arc::new(move || Some(good.to_owned()))));
        assert_eq!(
            traced(recogniser.headers(&call(), format)).as_deref(),
            Some(good)
        );
        recogniser.set_trace(Some(Arc::new(|| Some("00-not\r\nheader".to_owned()))));
        assert_eq!(
            traced(recogniser.headers(&call(), format)),
            None,
            "malformed"
        );
        recogniser.set_trace(Some(Arc::new(|| None)));
        assert_eq!(traced(recogniser.headers(&call(), format)), None);
    }
}
