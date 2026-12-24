//! How a model on a provider is reached: the address, the path, the model, the key, extra
//! headers, the time to connect and the size of an answer. Every value is checked when it is
//! set; the library reads no key from the environment.

use std::fmt;
use std::net::IpAddr;

use shruti_core::DurationMs;

/// Time to set up a connection, TLS included, unless set otherwise.
pub const CONNECT_TIMEOUT_DEFAULT_MS: u64 = 5_000;

/// Bytes of an answer read, unless set otherwise. A placement answer is a few kilobytes.
pub const ANSWER_BYTES_DEFAULT: u64 = 262_144;

/// The longest time to connect that can be set: a minute.
pub const CONNECT_TIMEOUT_MAX_MS: u64 = 60_000;

/// The most bytes of an answer that can be set to be read: 16 MiB.
pub const ANSWER_BYTES_MAX: u64 = 16_777_216;

/// The most tokens a model can be set to write.
pub const MAX_TOKENS_MAX: u32 = 1_000_000;

/// The longest value of a header, a key or a model name.
const VALUE_CHARS_MAX: usize = 4_096;

/// The longest address or path.
const ADDRESS_CHARS_MAX: usize = 2_048;

/// Why a setting was not taken. The names say which setting, never its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupError {
    /// The address is not `http://` or `https://` with a host, or holds a user name, a query,
    /// a fragment, a space or a control character.
    BadAddress,
    /// The address is plain `http://` to a host that is not this computer, and plain sending
    /// was not allowed with [`ModelSettings::allow_plain_http`].
    PlainHttp,
    /// The path does not start with `/`, or holds a space, `?`, `#` or a control character.
    BadPath,
    /// The model name is empty, too long, or holds a control character.
    BadModel,
    /// The key is empty, too long, or holds a character a header cannot carry.
    BadKey,
    /// A header name is not a plain token.
    BadHeader,
    /// A time or a size is 0, or above its most: the time to connect, the bytes of an answer
    /// or the tokens the model may write.
    BadLimit,
}

impl SetupError {
    /// A short name, for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            SetupError::BadAddress => "bad address",
            SetupError::PlainHttp => "plain http to another computer",
            SetupError::BadPath => "bad path",
            SetupError::BadModel => "bad model name",
            SetupError::BadKey => "bad key",
            SetupError::BadHeader => "bad header",
            SetupError::BadLimit => "time or size out of range",
        }
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for SetupError {}

/// A secret sent in a header: an API key or a private header's value. Its `Debug` shows that it
/// is set, never what it is, and it has no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// A secret the host read from wherever it keeps them.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadKey`] when it is empty, too long or holds a character a header cannot
    /// carry.
    pub fn new(value: String) -> Result<Secret, SetupError> {
        if is_header_value(&value) {
            Ok(Secret(value))
        } else {
            Err(SetupError::BadKey)
        }
    }

    /// The secret itself, for the header that carries it.
    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(redacted)")
    }
}

/// Everything a provider's model needs to be reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSettings {
    pub(crate) address: String,
    pub(crate) path: String,
    pub(crate) model: String,
    pub(crate) key: Option<Secret>,
    pub(crate) headers: Vec<(String, Secret)>,
    pub(crate) connect_timeout: DurationMs,
    pub(crate) plain_http: bool,
    pub(crate) answer_bytes_max: u64,
    pub(crate) max_tokens: Option<u32>,
}

impl ModelSettings {
    /// A model named `model` at `address` (such as `https://models.example`), on `path`.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadAddress`], [`SetupError::BadPath`] or [`SetupError::BadModel`].
    pub fn new(address: &str, path: &str, model: &str) -> Result<ModelSettings, SetupError> {
        let address = checked_address(address)?;
        if !is_plain_text(model) {
            return Err(SetupError::BadModel);
        }
        Ok(ModelSettings {
            address,
            path: checked_path(path)?,
            model: model.to_owned(),
            key: None,
            headers: Vec::new(),
            connect_timeout: DurationMs(CONNECT_TIMEOUT_DEFAULT_MS),
            plain_http: false,
            answer_bytes_max: ANSWER_BYTES_DEFAULT,
            max_tokens: None,
        })
    }

    /// The key the provider takes.
    #[must_use]
    pub fn with_key(self, key: Secret) -> ModelSettings {
        ModelSettings {
            key: Some(key),
            ..self
        }
    }

    /// One more header with every request.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadHeader`] when the name is not a plain token.
    pub fn with_header(mut self, name: &str, value: Secret) -> Result<ModelSettings, SetupError> {
        let token = !name.is_empty()
            && name.len() <= VALUE_CHARS_MAX
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        if !token {
            return Err(SetupError::BadHeader);
        }
        self.headers.push((name.to_owned(), value));
        Ok(self)
    }

    /// Another path than the provider's own, for a server that serves it elsewhere.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadPath`].
    pub fn with_path(self, path: &str) -> Result<ModelSettings, SetupError> {
        Ok(ModelSettings {
            path: checked_path(path)?,
            ..self
        })
    }

    /// Time to set up a connection, TLS included. The placer's budget bounds it too.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadLimit`] when it is 0 or above [`CONNECT_TIMEOUT_MAX_MS`].
    pub fn with_connect_timeout(self, timeout: DurationMs) -> Result<ModelSettings, SetupError> {
        within(timeout.0, CONNECT_TIMEOUT_MAX_MS)?;
        Ok(ModelSettings {
            connect_timeout: timeout,
            ..self
        })
    }

    /// Allows plain `http://` to another computer, such as a model server on the local network.
    /// Heard text then crosses the network unencrypted. Plain `http://` to this computer is
    /// always allowed.
    #[must_use]
    pub fn allow_plain_http(self, allowed: bool) -> ModelSettings {
        ModelSettings {
            plain_http: allowed,
            ..self
        }
    }

    /// Bytes of an answer read at most; a longer answer is a broken one.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadLimit`] when it is 0 or above [`ANSWER_BYTES_MAX`].
    pub fn with_answer_bytes_max(self, bytes: u64) -> Result<ModelSettings, SetupError> {
        within(bytes, ANSWER_BYTES_MAX)?;
        Ok(ModelSettings {
            answer_bytes_max: bytes,
            ..self
        })
    }

    /// Tokens the model may write, its thinking included where it thinks.
    ///
    /// # Errors
    ///
    /// [`SetupError::BadLimit`] when it is 0 or above [`MAX_TOKENS_MAX`].
    pub fn with_max_tokens(self, tokens: u32) -> Result<ModelSettings, SetupError> {
        within(u64::from(tokens), u64::from(MAX_TOKENS_MAX))?;
        Ok(ModelSettings {
            max_tokens: Some(tokens),
            ..self
        })
    }

    /// The model's name.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The whole address requests go to.
    pub(crate) fn endpoint(&self) -> String {
        format!("{}{}", self.address, self.path)
    }

    /// Checks that plain `http://` goes to this computer only, unless allowed.
    pub(crate) fn check_plain(&self) -> Result<(), SetupError> {
        let Some(rest) = self.address.strip_prefix("http://") else {
            return Ok(());
        };
        if self.plain_http || is_this_computer(host_of(rest)) {
            Ok(())
        } else {
            Err(SetupError::PlainHttp)
        }
    }
}

/// The address without a trailing `/`, when it is a plain `http(s)://host[:port][/path]`.
fn checked_address(address: &str) -> Result<String, SetupError> {
    let trimmed = address.trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or(SetupError::BadAddress)?;
    let fits = trimmed.len() <= ADDRESS_CHARS_MAX
        && !host_of(rest).is_empty()
        && !rest.contains(['@', '?', '#', ' ', '\\'])
        && !rest.chars().any(char::is_control);
    if fits {
        Ok(trimmed.to_owned())
    } else {
        Err(SetupError::BadAddress)
    }
}

/// A path that starts with `/` and holds nothing a path may not.
fn checked_path(path: &str) -> Result<String, SetupError> {
    let fits = path.starts_with('/')
        && path.len() <= ADDRESS_CHARS_MAX
        && !path.contains(['?', '#', ' '])
        && !path.chars().any(char::is_control);
    if fits {
        Ok(path.to_owned())
    } else {
        Err(SetupError::BadPath)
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

/// Checks that a time or a size is at least 1 and at most `most`.
fn within(value: u64, most: u64) -> Result<(), SetupError> {
    if (1..=most).contains(&value) {
        Ok(())
    } else {
        Err(SetupError::BadLimit)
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
fn is_plain_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= VALUE_CHARS_MAX && !text.chars().any(char::is_control)
}

/// Text a header value can carry: visible ASCII and spaces, not empty, of a sane length.
fn is_header_value(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= VALUE_CHARS_MAX
        && text
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_paths_are_checked() {
        let settings = ModelSettings::new("https://models.example/", "/v1/messages", "m").unwrap();
        assert_eq!(settings.endpoint(), "https://models.example/v1/messages");
        for bad in [
            "models.example",
            "ftp://models.example",
            "https://",
            "https://a@b",
        ] {
            assert_eq!(
                ModelSettings::new(bad, "/v1", "m"),
                Err(SetupError::BadAddress)
            );
        }
        assert_eq!(
            ModelSettings::new("https://a.example", "v1", "m"),
            Err(SetupError::BadPath)
        );
        assert_eq!(
            ModelSettings::new("https://a.example", "/v1", ""),
            Err(SetupError::BadModel)
        );
    }

    // covers: REQ-AIPLACE-007
    #[test]
    fn plain_http_goes_to_this_computer_only_unless_allowed() {
        for near in [
            "http://127.0.0.1:8080",
            "http://localhost",
            "http://[::1]:9000",
        ] {
            let settings = ModelSettings::new(near, "/v1", "m").unwrap();
            assert_eq!(settings.check_plain(), Ok(()), "{near}");
        }
        for far in [
            "http://models.example",
            "http://127.attacker.example",
            "http://127.0.0.1.attacker.example:80",
            "http://localhost.attacker.example",
            "http://[::2]",
        ] {
            let settings = ModelSettings::new(far, "/v1", "m").unwrap();
            assert_eq!(settings.check_plain(), Err(SetupError::PlainHttp), "{far}");
            assert_eq!(settings.allow_plain_http(true).check_plain(), Ok(()));
        }
    }

    type Set = fn(ModelSettings) -> Result<ModelSettings, SetupError>;

    // covers: REQ-AIPLACE-008
    #[test]
    fn times_and_sizes_out_of_range_are_refused() {
        let settings = ModelSettings::new("https://a.example", "/v1", "m").unwrap();
        let out_of_range: [Set; 6] = [
            |settings| settings.with_connect_timeout(DurationMs(0)),
            |settings| settings.with_connect_timeout(DurationMs(CONNECT_TIMEOUT_MAX_MS + 1)),
            |settings| settings.with_answer_bytes_max(0),
            |settings| settings.with_answer_bytes_max(ANSWER_BYTES_MAX + 1),
            |settings| settings.with_max_tokens(0),
            |settings| settings.with_max_tokens(MAX_TOKENS_MAX + 1),
        ];
        for (number, set) in out_of_range.iter().enumerate() {
            assert_eq!(set(settings.clone()), Err(SetupError::BadLimit), "{number}");
        }
    }

    // covers: REQ-AIPLACE-008
    #[test]
    fn the_least_and_most_times_and_sizes_are_taken() {
        let settings = ModelSettings::new("https://a.example", "/v1", "m").unwrap();
        let fine = settings
            .clone()
            .with_connect_timeout(DurationMs(1))
            .and_then(|settings| settings.with_answer_bytes_max(1))
            .and_then(|settings| settings.with_max_tokens(1))
            .unwrap();
        assert_eq!(
            (fine.connect_timeout, fine.answer_bytes_max),
            (DurationMs(1), 1)
        );
        assert_eq!(fine.max_tokens, Some(1));
        let most = settings
            .with_connect_timeout(DurationMs(CONNECT_TIMEOUT_MAX_MS))
            .and_then(|settings| settings.with_answer_bytes_max(ANSWER_BYTES_MAX))
            .and_then(|settings| settings.with_max_tokens(MAX_TOKENS_MAX));
        assert!(most.is_ok());
    }

    #[test]
    fn a_secret_never_shows() {
        let key = Secret::new("sk-very-secret".to_owned()).unwrap();
        let settings = ModelSettings::new("https://a.example", "/v1", "m")
            .unwrap()
            .with_key(key.clone())
            .with_header("X-Extra", key)
            .unwrap();
        let shown = format!("{settings:?}");
        assert!(!shown.contains("very-secret"));
        assert!(shown.contains("redacted"));
        assert_eq!(Secret::new("a\nb".to_owned()), Err(SetupError::BadKey));
    }
}
