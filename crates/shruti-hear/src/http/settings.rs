//! How an [`crate::HttpRecogniser`] reaches its server: the address, the model, the key, extra
//! headers, the time it may take to connect and the sizes it sends and reads. Every value is
//! checked when it is set, so a recogniser is never made from settings it cannot send.

use std::fmt;
use std::net::IpAddr;

use shruti_core::DurationMs;

/// The path of the transcription interface, after the base address.
pub const TRANSCRIPTIONS_PATH: &str = "/v1/audio/transcriptions";

/// Time to set up a connection, TLS included, unless set otherwise.
pub const CONNECT_TIMEOUT_DEFAULT_MS: u64 = 5_000;

/// Characters of the word list sent as the prompt, unless set otherwise. Whisper reads about 224
/// tokens of prompt; this many characters stay under that for ordinary words.
pub const PROMPT_CHARS_DEFAULT: usize = 600;

/// Bytes of an answer read, unless set otherwise. An answer is a few kilobytes of JSON.
pub const ANSWER_BYTES_DEFAULT: u64 = 1_048_576;

/// Bytes of sound sent at most, unless set otherwise: the upload limit of the widely used hosted
/// interface. A longer clip is refused before it is sent.
pub const SOUND_BYTES_DEFAULT: u64 = 26_214_400;

/// The longest time to connect that can be set: a minute.
pub const CONNECT_TIMEOUT_MAX_MS: u64 = 60_000;

/// The most characters of prompt that can be set.
pub const PROMPT_CHARS_MAX: usize = 8_192;

/// The most bytes of an answer that can be set to be read: 64 MiB.
pub const ANSWER_BYTES_MAX: u64 = 67_108_864;

/// The most bytes of sound that can be set to be sent: 1 GiB.
pub const SOUND_BYTES_MAX: u64 = 1_073_741_824;

/// The longest value of a header, a key, a model name or a dictation id.
const VALUE_CHARS_MAX: usize = 4_096;

/// The longest base address.
const ADDRESS_CHARS_MAX: usize = 2_048;

/// Why a setting was not taken. The names say which setting, never its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HttpSetupError {
    /// The base address is not `http://` or `https://` with a host, or holds a user name,
    /// a query, a fragment, a space or a control character.
    BadAddress,
    /// The address is plain `http://` to a host that is not this computer, and plain sending
    /// was not allowed with [`HttpSettings::allow_plain_http`].
    PlainHttp,
    /// The path does not start with `/`, or holds a space, `?`, `#` or a control character.
    BadPath,
    /// The model name is empty, too long, or holds a control character.
    BadModel,
    /// The key is empty, too long, or holds a character a header cannot carry.
    BadKey,
    /// A header name is not a plain token, or its value holds a character a header cannot carry.
    BadHeader,
    /// The dictation id is empty, too long, or holds a character a header cannot carry.
    BadDictationId,
    /// A time or a size is out of range: the time to connect, the bytes of an answer or of
    /// sound 0 or above their most, or the prompt's characters above their most.
    BadLimit,
    /// A field of the JSON recogniser (a form field, a query parameter, the file's field or
    /// name, a language code) is empty, too long or holds a character it cannot carry, or a
    /// form field was set for a raw WAV body.
    BadField,
    /// A path into the JSON recogniser's answer is empty, too long, or holds a space or a
    /// control character.
    BadAnswerPath,
}

impl HttpSetupError {
    /// A short name, for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            HttpSetupError::BadAddress => "bad address",
            HttpSetupError::PlainHttp => "plain http to another computer",
            HttpSetupError::BadPath => "bad path",
            HttpSetupError::BadModel => "bad model name",
            HttpSetupError::BadKey => "bad key",
            HttpSetupError::BadHeader => "bad header",
            HttpSetupError::BadDictationId => "bad dictation id",
            HttpSetupError::BadLimit => "time or size out of range",
            HttpSetupError::BadField => "bad field",
            HttpSetupError::BadAnswerPath => "bad answer path",
        }
    }
}

impl fmt::Display for HttpSetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for HttpSetupError {}

/// A secret sent in a header: an API key or the value of a private header. Its `Debug` shows
/// that it is set, never what it is, and it has no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// A secret the host read from wherever it keeps them; the library reads none itself.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadKey`] when it is empty, too long or holds a character a header
    /// cannot carry.
    pub fn new(value: String) -> Result<Secret, HttpSetupError> {
        if is_header_value(&value) {
            Ok(Secret(value))
        } else {
            Err(HttpSetupError::BadKey)
        }
    }

    /// The secret itself, for the header that carries it: a recogniser's or a placer's.
    #[must_use]
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(redacted)")
    }
}

/// Everything an [`crate::HttpRecogniser`] needs to reach its server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpSettings {
    pub(crate) address: String,
    pub(crate) path: String,
    pub(crate) model: String,
    pub(crate) key: Option<Secret>,
    pub(crate) headers: Vec<(String, Secret)>,
    pub(crate) connect_timeout: DurationMs,
    pub(crate) word_times: bool,
    pub(crate) plain_http: bool,
    pub(crate) prompt_chars_max: usize,
    pub(crate) answer_bytes_max: u64,
    pub(crate) sound_bytes_max: u64,
}

impl HttpSettings {
    /// A server at `address` (such as `https://speech.example`), hearing with `model`. The
    /// transcription path is added to the address. No key, no extra header, no word times.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAddress`] or [`HttpSetupError::BadModel`].
    pub fn new(address: &str, model: &str) -> Result<HttpSettings, HttpSetupError> {
        let address = checked_address(address)?;
        if !is_plain_text(model) {
            return Err(HttpSetupError::BadModel);
        }
        Ok(HttpSettings {
            address,
            path: TRANSCRIPTIONS_PATH.to_owned(),
            model: model.to_owned(),
            key: None,
            headers: Vec::new(),
            connect_timeout: DurationMs(CONNECT_TIMEOUT_DEFAULT_MS),
            word_times: false,
            plain_http: false,
            prompt_chars_max: PROMPT_CHARS_DEFAULT,
            answer_bytes_max: ANSWER_BYTES_DEFAULT,
            sound_bytes_max: SOUND_BYTES_DEFAULT,
        })
    }

    /// Sends this key as `Authorization: Bearer <key>`.
    #[must_use]
    pub fn with_key(self, key: Secret) -> HttpSettings {
        HttpSettings {
            key: Some(key),
            ..self
        }
    }

    /// Sends one more header with every request, such as a provider's version header.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadHeader`] when the name is not a plain token.
    pub fn with_header(
        mut self,
        name: &str,
        value: Secret,
    ) -> Result<HttpSettings, HttpSetupError> {
        if !is_header_name(name) {
            return Err(HttpSetupError::BadHeader);
        }
        self.headers.push((name.to_owned(), value));
        Ok(self)
    }

    /// Another path than [`TRANSCRIPTIONS_PATH`], for a server that serves it elsewhere.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadPath`].
    pub fn with_path(self, path: &str) -> Result<HttpSettings, HttpSetupError> {
        let fits = path.starts_with('/')
            && path.len() <= ADDRESS_CHARS_MAX
            && !path.contains(['?', '#', ' '])
            && !path.chars().any(char::is_control);
        if !fits {
            return Err(HttpSetupError::BadPath);
        }
        Ok(HttpSettings {
            path: path.to_owned(),
            ..self
        })
    }

    /// Time to set up a connection, TLS included. The request's budget bounds it too.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above a minute (60 000 ms).
    pub fn with_connect_timeout(self, timeout: DurationMs) -> Result<HttpSettings, HttpSetupError> {
        within(timeout.0, 1, CONNECT_TIMEOUT_MAX_MS)?;
        Ok(HttpSettings {
            connect_timeout: timeout,
            ..self
        })
    }

    /// Asks the server for the time of each word.
    #[must_use]
    pub fn with_word_times(self, wanted: bool) -> HttpSettings {
        HttpSettings {
            word_times: wanted,
            ..self
        }
    }

    /// Allows plain `http://` to another computer, such as a server on the local network. Sound
    /// then crosses the network unencrypted. Plain `http://` to this computer is always allowed.
    #[must_use]
    pub fn allow_plain_http(self, allowed: bool) -> HttpSettings {
        HttpSettings {
            plain_http: allowed,
            ..self
        }
    }

    /// Characters of the word list sent as the prompt; 0 sends no prompt.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is above 8 192.
    pub fn with_prompt_chars_max(self, chars: usize) -> Result<HttpSettings, HttpSetupError> {
        if chars > PROMPT_CHARS_MAX {
            return Err(HttpSetupError::BadLimit);
        }
        Ok(HttpSettings {
            prompt_chars_max: chars,
            ..self
        })
    }

    /// Bytes of an answer read at most; a longer answer is a broken one.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 64 MiB.
    pub fn with_answer_bytes_max(self, bytes: u64) -> Result<HttpSettings, HttpSetupError> {
        within(bytes, 1, ANSWER_BYTES_MAX)?;
        Ok(HttpSettings {
            answer_bytes_max: bytes,
            ..self
        })
    }

    /// Bytes of sound sent at most; a longer clip is refused before it is sent.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 1 GiB.
    pub fn with_sound_bytes_max(self, bytes: u64) -> Result<HttpSettings, HttpSetupError> {
        within(bytes, 1, SOUND_BYTES_MAX)?;
        Ok(HttpSettings {
            sound_bytes_max: bytes,
            ..self
        })
    }

    /// The whole address requests go to.
    pub(crate) fn endpoint(&self) -> String {
        format!("{}{}", self.address, self.path)
    }

    /// Checks that plain `http://` goes to this computer only, unless allowed.
    pub(crate) fn check_plain(&self) -> Result<(), HttpSetupError> {
        check_plain_address(&self.address, self.plain_http)
    }
}

/// Checks that an address sends plain `http://` to this computer only, unless `allowed`.
pub(crate) fn check_plain_address(address: &str, allowed: bool) -> Result<(), HttpSetupError> {
    let Some(rest) = address.strip_prefix("http://") else {
        return Ok(());
    };
    if allowed || is_this_computer(host_of(rest)) {
        Ok(())
    } else {
        Err(HttpSetupError::PlainHttp)
    }
}

/// A dictation id checked for a header: the host's own id, joined with each request key.
pub(crate) fn checked_dictation_id(id: &str) -> Result<String, HttpSetupError> {
    if is_header_value(id) && !id.contains(' ') {
        Ok(id.to_owned())
    } else {
        Err(HttpSetupError::BadDictationId)
    }
}

/// The address without a trailing `/`, when it is a plain `http(s)://host[:port][/path]`.
pub(crate) fn checked_address(address: &str) -> Result<String, HttpSetupError> {
    let trimmed = address.trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or(HttpSetupError::BadAddress)?;
    let fits = trimmed.len() <= ADDRESS_CHARS_MAX
        && !host_of(rest).is_empty()
        && !rest.contains(['@', '?', '#', ' ', '\\'])
        && !rest.chars().any(char::is_control);
    if fits {
        Ok(trimmed.to_owned())
    } else {
        Err(HttpSetupError::BadAddress)
    }
}

/// The host of `host[:port][/path]`, without the port.
fn host_of(rest: &str) -> &str {
    let authority = rest.split('/').next().unwrap_or_default();
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or_default();
    }
    authority.split(':').next().unwrap_or_default()
}

/// Checks that a time or a size is between `least` and `most`, both included.
pub(crate) fn within(value: u64, least: u64, most: u64) -> Result<(), HttpSetupError> {
    if (least..=most).contains(&value) {
        Ok(())
    } else {
        Err(HttpSetupError::BadLimit)
    }
}

/// Whether a host names this computer: the name `localhost`, or a loopback address written as
/// an address (`127.0.0.1`, `::1`). A name that only starts like one, such as
/// `127.host.example`, is another computer.
fn is_this_computer(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// Printable text of a sane length: no control character.
pub(crate) fn is_plain_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= VALUE_CHARS_MAX && !text.chars().any(char::is_control)
}

/// Text a header value can carry: visible ASCII and spaces, not empty, of a sane length.
pub(crate) fn is_header_value(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= VALUE_CHARS_MAX
        && text
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

/// A header name: a token of letters, digits and `-`.
pub(crate) fn is_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= VALUE_CHARS_MAX
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_checked() {
        let settings = HttpSettings::new("https://speech.example/", "small").unwrap();
        assert_eq!(
            settings.endpoint(),
            "https://speech.example/v1/audio/transcriptions"
        );
        for bad in [
            "speech.example",
            "ftp://speech.example",
            "https://",
            "https://user:word@speech.example",
            "https://speech.example/?a=b",
        ] {
            assert_eq!(
                HttpSettings::new(bad, "small"),
                Err(HttpSetupError::BadAddress)
            );
        }
    }

    // covers: REQ-HTTP-006
    #[test]
    fn plain_http_goes_to_this_computer_only_unless_allowed() {
        for near in [
            "http://127.0.0.1:8080",
            "http://localhost",
            "http://[::1]:9000",
        ] {
            let settings = HttpSettings::new(near, "small").unwrap();
            assert_eq!(settings.check_plain(), Ok(()), "{near}");
        }
        for far in [
            "http://speech.example",
            "http://127.attacker.example",
            "http://127.0.0.1.attacker.example:80",
            "http://localhost.attacker.example",
            "http://[::2]",
        ] {
            let settings = HttpSettings::new(far, "small").unwrap();
            assert_eq!(
                settings.check_plain(),
                Err(HttpSetupError::PlainHttp),
                "{far}"
            );
            assert_eq!(settings.allow_plain_http(true).check_plain(), Ok(()));
        }
    }

    type Set = fn(HttpSettings) -> Result<HttpSettings, HttpSetupError>;

    // covers: REQ-HTTP-009
    #[test]
    fn times_and_sizes_out_of_range_are_refused() {
        let settings = HttpSettings::new("https://speech.example", "small").unwrap();
        let out_of_range: [Set; 7] = [
            |settings| settings.with_connect_timeout(DurationMs(0)),
            |settings| settings.with_connect_timeout(DurationMs(CONNECT_TIMEOUT_MAX_MS + 1)),
            |settings| settings.with_answer_bytes_max(0),
            |settings| settings.with_answer_bytes_max(ANSWER_BYTES_MAX + 1),
            |settings| settings.with_sound_bytes_max(0),
            |settings| settings.with_sound_bytes_max(SOUND_BYTES_MAX + 1),
            |settings| settings.with_prompt_chars_max(PROMPT_CHARS_MAX + 1),
        ];
        for (number, set) in out_of_range.iter().enumerate() {
            assert_eq!(
                set(settings.clone()),
                Err(HttpSetupError::BadLimit),
                "{number}"
            );
        }
    }

    // covers: REQ-HTTP-009
    #[test]
    fn the_least_and_most_times_and_sizes_are_taken() {
        let settings = HttpSettings::new("https://speech.example", "small").unwrap();
        let fine = settings
            .clone()
            .with_connect_timeout(DurationMs(1))
            .and_then(|settings| settings.with_answer_bytes_max(1))
            .and_then(|settings| settings.with_sound_bytes_max(1))
            .and_then(|settings| settings.with_prompt_chars_max(0))
            .unwrap();
        assert_eq!(
            (fine.connect_timeout, fine.answer_bytes_max),
            (DurationMs(1), 1)
        );
        assert_eq!((fine.sound_bytes_max, fine.prompt_chars_max), (1, 0));
        let most = settings
            .with_connect_timeout(DurationMs(CONNECT_TIMEOUT_MAX_MS))
            .and_then(|settings| settings.with_answer_bytes_max(ANSWER_BYTES_MAX))
            .and_then(|settings| settings.with_sound_bytes_max(SOUND_BYTES_MAX))
            .and_then(|settings| settings.with_prompt_chars_max(PROMPT_CHARS_MAX));
        assert!(most.is_ok());
    }

    #[test]
    fn a_secret_never_shows() {
        let key = Secret::new("sk-very-secret".to_owned()).unwrap();
        let settings = HttpSettings::new("https://speech.example", "small")
            .unwrap()
            .with_key(key.clone())
            .with_header("X-Extra", key)
            .unwrap();
        let shown = format!("{settings:?}");
        assert!(!shown.contains("very-secret"));
        assert!(shown.contains("redacted"));
        assert_eq!(
            Secret::new("line\nbreak".to_owned()),
            Err(HttpSetupError::BadKey)
        );
    }

    #[test]
    fn headers_and_ids_are_checked() {
        let settings = HttpSettings::new("https://speech.example", "small").unwrap();
        let value = Secret::new("v".to_owned()).unwrap();
        assert_eq!(
            settings.with_header("Bad Name", value),
            Err(HttpSetupError::BadHeader)
        );
        assert!(checked_dictation_id("dictation-7").is_ok());
        assert_eq!(
            checked_dictation_id("two words"),
            Err(HttpSetupError::BadDictationId)
        );
    }
}
