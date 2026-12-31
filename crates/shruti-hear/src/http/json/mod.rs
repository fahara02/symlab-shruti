//! A recogniser on any server that takes a WAV file over HTTP and answers JSON, set up rather
//! than written: how the sound, the language, the key, fixed fields and the word list are sent,
//! and where in the answer the text, the words and the flags are ([`HttpJsonSettings`]).
//!
//! It keeps the rules of [`crate::HttpRecogniser`]: the request's budget is a hard deadline, a
//! status other than 200 is a typed failure (so the core asks the next recogniser), plain
//! `http://` goes to this computer only unless allowed, and no sound, word, text or key reaches
//! a log, an error or a `Debug` form. Empty text, or the silence flag, is an answer: nothing was
//! heard.

mod read;
mod settings;
mod setup;

use std::fmt;
use std::time::{Duration, Instant};

pub use settings::{
    AnswerPaths, Body, Field, HttpJsonSettings, Sent, WORD_LIST_DEFAULT, WORD_LIST_MAX,
};

use crate::http::answer::{failure_of_error, failure_of_response};
use crate::http::form::{language_code, multipart, wav};
use crate::http::settings::HttpSetupError;
use crate::recognise::{HearFailure, Heard, HeardTimed, Recognise, Request, refuse_empty};
use crate::turns::Diarized;

/// Bytes of one sample in the WAV file sent.
const SAMPLE_BYTES: u64 = 2;

/// The longest word of the word list sent; longer words are left out.
const WORD_CHARS_MAX: usize = 100;

/// The one status that carries an answer.
const OK: u16 = 200;

/// A recogniser on a server that takes a WAV file and answers JSON, as its settings describe.
///
/// ```no_run
/// use shruti_hear::{AnswerPaths, Body, Field, HttpJsonRecogniser, HttpJsonSettings, Secret, Sent};
///
/// # fn main() -> Result<(), shruti_hear::HttpSetupError> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let mut answer = AnswerPaths::new("text");
/// answer.words = Some("words".to_owned());
/// answer.word_type = Some("type".to_owned());
/// answer.word_type_spacing = Some("spacing".to_owned());
/// answer.word_logprob = Some("logprob".to_owned());
/// let settings = HttpJsonSettings::new("https://speech.example/v1/speech-to-text")?
///     .with_body(Body::multipart("file"))?
///     .with_language(Sent::Form, "language_code")?
///     .with_key("x-api-key", "", key)?
///     .with_field(Field::form("model_id", "model-name"))?
///     .with_language_field("en", Field::form("numbers_format", "digits"))?
///     .with_word_list(Sent::Form, "keyterms")?
///     .with_answer(answer)?;
/// let recogniser = HttpJsonRecogniser::new(settings)?;
/// # Ok(())
/// # }
/// ```
pub struct HttpJsonRecogniser {
    settings: HttpJsonSettings,
    agent: ureq::Agent,
}

impl HttpJsonRecogniser {
    /// A recogniser with these settings. Nothing is sent until the first clip.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::PlainHttp`] when plain `http://` would go to another computer without
    /// being allowed; [`HttpSetupError::BadField`] when a form field is set for a raw WAV body.
    pub fn new(settings: HttpJsonSettings) -> Result<HttpJsonRecogniser, HttpSetupError> {
        settings.check()?;
        Ok(HttpJsonRecogniser {
            agent: crate::http::agent_for(settings.connect_timeout),
            settings,
        })
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &HttpJsonSettings {
        &self.settings
    }

    /// Hears one clip: builds the request, sends it within the budget, reads the answer.
    fn hear_timed(&self, request: &Request<'_>) -> Result<Diarized, HearFailure> {
        refuse_empty(request)?;
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(request.budget.0))
            .ok_or(HearFailure::Error)?;
        let sound_bytes = u64::try_from(request.sound.len())
            .ok()
            .and_then(|samples| samples.checked_mul(SAMPLE_BYTES))
            .ok_or(HearFailure::Refused)?;
        if sound_bytes > self.settings.sound_bytes_max {
            return Err(HearFailure::Refused);
        }
        let wav = wav(request.sound, request.sample_rate).ok_or(HearFailure::Refused)?;
        let (query, form) = self.values(request)?;
        let (content_type, body) = self.body(&form, wav)?;
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(HearFailure::TimedOut)?;
        let mut response = self.post(
            &with_query(&self.settings.url, &query),
            &content_type,
            (body, left),
        )?;
        let status = response.status().as_u16();
        if status != OK {
            return Err(failure_of_response(&response));
        }
        let answer = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        read::heard_of(
            &answer,
            &self.settings.answer,
            self.settings.word_speaker.as_deref(),
        )
    }

    /// The values of one request, to the query and to the form: the language, the fixed fields
    /// for all and for this language, and the word list unless it is off for the language.
    fn values(&self, request: &Request<'_>) -> Result<(Values, Values), HearFailure> {
        let mut values = Vec::new();
        if let Some((sent, name)) = &self.settings.language {
            values.push((*sent, name.clone(), self.code_of(request.language)?));
        }
        let fields = self.settings.fields.iter().filter(|(language, _)| {
            language
                .as_deref()
                .is_none_or(|language| same_language(language, request.language))
        });
        values
            .extend(fields.map(|(_, field)| (field.sent, field.name.clone(), field.value.clone())));
        let off = self.settings.word_list_off.iter();
        let words_off = off
            .clone()
            .any(|language| same_language(language, request.language));
        if let (Some((sent, name)), false) = (&self.settings.word_list, words_off) {
            let words = sendable_words(request.words, self.settings.word_list_max);
            values.extend(words.map(|word| (*sent, name.clone(), word.to_owned())));
        }
        let (query, form) = values
            .into_iter()
            .partition(|(sent, _, _)| *sent == Sent::Query);
        let pairs = |values: Vec<(Sent, String, String)>| {
            values
                .into_iter()
                .map(|(_, name, value)| (name, value))
                .collect()
        };
        Ok((pairs(query), pairs(form)))
    }

    /// The provider's code for a language: the one set for it, else its code without region.
    fn code_of(&self, language: &str) -> Result<String, HearFailure> {
        let set = self.settings.language_codes.iter();
        let found = set
            .clone()
            .find(|(known, _)| same_language(known, language));
        match found {
            Some((_, code)) => Ok(code.clone()),
            None => language_code(language).ok_or(HearFailure::Refused),
        }
    }

    /// The body and its content type: the WAV alone, or a form with the WAV in it.
    fn body(&self, form: &Values, wav: Vec<u8>) -> Result<(String, Vec<u8>), HearFailure> {
        match &self.settings.body {
            settings::Body::RawWav => Ok(("audio/wav".to_owned(), wav)),
            settings::Body::Multipart {
                file_field,
                file_name,
            } => {
                let texts: Vec<(&str, &str)> = form
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                let made =
                    multipart(&texts, (file_field, file_name), &wav).ok_or(HearFailure::Error)?;
                Ok((made.content_type, made.body))
            }
        }
    }

    /// Sends the request, with `left` to do it in; the server's response, unread.
    fn post(
        &self,
        url: &str,
        content_type: &str,
        (body, left): (Vec<u8>, Duration),
    ) -> Result<ureq::http::Response<ureq::Body>, HearFailure> {
        let connect = Duration::from_millis(self.settings.connect_timeout.0).min(left);
        let mut builder = self
            .agent
            .post(url)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .header("Content-Type", content_type)
            .header("Accept", "application/json");
        if let Some(key) = &self.settings.key {
            let value = format!("{}{}", key.prefix, key.secret.reveal());
            builder = builder.header(key.header.as_str(), value);
        }
        builder
            .send(body.as_slice())
            .map_err(|error| failure_of_error(&error))
    }
}

impl Recognise for HttpJsonRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        self.hear_timed(request)
            .map(|diarized| diarized.timed.heard)
    }

    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        let _unused = request_key;
        self.hear_timed(request).map(|diarized| diarized.timed)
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

impl fmt::Debug for HttpJsonRecogniser {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpJsonRecogniser")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// Names and values of one part of a request.
type Values = Vec<(String, String)>;

/// True when a language the settings name is the language of the request: the same code, or
/// the request's code without its region.
fn same_language(named: &str, requested: &str) -> bool {
    named.eq_ignore_ascii_case(requested)
        || language_code(requested).is_some_and(|code| code.eq_ignore_ascii_case(named))
}

/// The words of the word list that can be sent, at most `max`: trimmed, not empty, without a
/// control character, not too long.
fn sendable_words(words: &[String], max: usize) -> impl Iterator<Item = &str> {
    let fits = |word: &&str| {
        !word.is_empty()
            && word.chars().count() <= WORD_CHARS_MAX
            && !word.chars().any(char::is_control)
    };
    words.iter().map(|word| word.trim()).filter(fits).take(max)
}

/// The address with its query: every name and value percent-encoded.
fn with_query(url: &str, query: &Values) -> String {
    if query.is_empty() {
        return url.to_owned();
    }
    let pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", encoded(name), encoded(value)))
        .collect();
    format!("{url}?{}", pairs.join("&"))
}

/// Text for a query: unreserved characters as they are, every other byte as `%XX`.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_encoded() {
        let query = vec![
            ("language".to_owned(), "en".to_owned()),
            ("keyterms".to_owned(), "a b&c".to_owned()),
        ];
        assert_eq!(
            with_query("http://127.0.0.1/transcribe", &query),
            "http://127.0.0.1/transcribe?language=en&keyterms=a%20b%26c"
        );
        assert_eq!(with_query("http://h/x", &Vec::new()), "http://h/x");
    }

    #[test]
    fn languages_match_with_or_without_region() {
        assert!(same_language("en", "en-GB"));
        assert!(same_language("EN", "en"));
        assert!(!same_language("bn", "en"));
    }
}
