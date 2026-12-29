//! What an [`super::OpenRouterProvider`] is set up with: its name, the model, the key, the way
//! the clip is sent, and limits. Nothing here is a secret but the key, and the key's `Debug`
//! shows only that it is set.

use std::fmt;

use shruti_hear::{ANSWER_BYTES_DEFAULT, CONNECT_TIMEOUT_DEFAULT_MS, SOUND_BYTES_DEFAULT, Secret};

/// OpenRouter's interface, where a provider is not pointed elsewhere.
pub const OPENROUTER_ADDRESS: &str = "https://openrouter.ai/api/v1";
/// The path of the chat interface, after the address.
pub const CHAT_PATH: &str = "/chat/completions";
/// The path of the transcription interface, after the address.
pub const TRANSCRIPTIONS_PATH: &str = "/audio/transcriptions";
/// The most key terms sent, by default.
pub const KEYTERMS_DEFAULT: usize = 100;
/// The longest key term OpenRouter's transcription interface takes, in characters.
pub const KEYTERM_CHARS_MAX: usize = 100;
/// The longest provider name, model id or header value taken.
const TEXT_CHARS_MAX: usize = 256;

/// How the clip goes to OpenRouter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mode {
    /// `POST /chat/completions` to a model that hears sound (a Gemini audio model, for
    /// instance): the clip is an `input_audio` part beside a fixed transcription instruction.
    Chat,
    /// `POST /audio/transcriptions` to a speech-to-text model (ElevenLabs Scribe, Whisper and
    /// others): the clip as `input_audio`, the language as its code, key terms as `keyterms`.
    Transcription,
}

/// Why settings were refused. The names say what is wrong, never the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenRouterSetupError {
    /// The provider name is empty, too long, or holds a control character.
    BadName,
    /// The model id is empty, too long, or holds a space or a control character.
    BadModel,
    /// The address is not `https://`, or `http://` to this computer only.
    BadAddress,
    /// A header value is empty, too long, or holds a character a header cannot carry.
    BadHeader,
}

impl OpenRouterSetupError {
    /// A short name, for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            OpenRouterSetupError::BadName => "bad provider name",
            OpenRouterSetupError::BadModel => "bad model id",
            OpenRouterSetupError::BadAddress => "bad address",
            OpenRouterSetupError::BadHeader => "bad header value",
        }
    }
}

impl fmt::Display for OpenRouterSetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for OpenRouterSetupError {}

/// Everything an [`super::OpenRouterProvider`] needs. Its `Debug` never shows the key.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpenRouterSettings {
    /// The provider's name in the router's settings, such as `gemini-openrouter`.
    pub name: String,
    /// The model id, such as `google/gemini-3-flash-preview` or `elevenlabs/scribe-v2`.
    pub model: String,
    /// How the clip is sent.
    pub mode: Mode,
    /// The most key terms sent (0: none). A transcription model that takes no `keyterms`
    /// refuses a request with them: set 0 for it.
    pub keyterms_max: usize,
    /// `HTTP-Referer`, naming the application to OpenRouter; `None` sends none.
    pub referer: Option<String>,
    /// `X-Title`, the application's title at OpenRouter; `None` sends none.
    pub title: Option<String>,
    /// The most milliseconds to connect, within the clip's budget.
    pub connect_timeout_ms: u64,
    /// The most bytes of sound sent; a longer clip is refused before sending.
    pub sound_bytes_max: u64,
    /// The most bytes of an answer read.
    pub answer_bytes_max: u64,
    /// The interface's address, without a trailing `/`; set by `with_address` alone.
    pub(crate) address: String,
    /// The key, sent as `Authorization: Bearer`.
    pub(crate) key: Secret,
}

impl OpenRouterSettings {
    /// Settings for `model`, named `name`, sent with `key` to OpenRouter in `mode`.
    ///
    /// # Errors
    ///
    /// [`OpenRouterSetupError::BadName`] or [`OpenRouterSetupError::BadModel`].
    pub fn new(
        name: &str,
        model: &str,
        mode: Mode,
        key: Secret,
    ) -> Result<OpenRouterSettings, OpenRouterSetupError> {
        if !is_clean(name) {
            return Err(OpenRouterSetupError::BadName);
        }
        if !is_clean(model) || model.contains(char::is_whitespace) {
            return Err(OpenRouterSetupError::BadModel);
        }
        Ok(OpenRouterSettings {
            name: name.to_owned(),
            model: model.to_owned(),
            mode,
            address: OPENROUTER_ADDRESS.to_owned(),
            keyterms_max: KEYTERMS_DEFAULT,
            referer: None,
            title: None,
            connect_timeout_ms: CONNECT_TIMEOUT_DEFAULT_MS,
            sound_bytes_max: SOUND_BYTES_DEFAULT,
            answer_bytes_max: ANSWER_BYTES_DEFAULT,
            key,
        })
    }

    /// The same settings at another address: `https://`, or `http://` to this computer (a
    /// local relay, or a test's server).
    ///
    /// # Errors
    ///
    /// [`OpenRouterSetupError::BadAddress`]; the settings are dropped.
    pub fn with_address(mut self, address: &str) -> Result<Self, OpenRouterSetupError> {
        let address = address.trim_end_matches('/');
        if !is_https(address) && !is_local_http(address) {
            return Err(OpenRouterSetupError::BadAddress);
        }
        address.clone_into(&mut self.address);
        Ok(self)
    }

    /// The same settings sending at most `max` key terms.
    #[must_use]
    pub const fn with_keyterms_max(mut self, max: usize) -> OpenRouterSettings {
        self.keyterms_max = max;
        self
    }

    /// The same settings sending `HTTP-Referer` and `X-Title`; `None` sends neither one.
    ///
    /// # Errors
    ///
    /// [`OpenRouterSetupError::BadHeader`]; the settings are dropped.
    pub fn with_app(
        mut self,
        referer: Option<&str>,
        title: Option<&str>,
    ) -> Result<Self, OpenRouterSetupError> {
        let checked = |value: Option<&str>| match value {
            Some(text) if !is_header_value(text) => Err(OpenRouterSetupError::BadHeader),
            other => Ok(other.map(str::to_owned)),
        };
        self.referer = checked(referer)?;
        self.title = checked(title)?;
        Ok(self)
    }

    /// The interface's address, without a trailing `/`.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The whole address of the interface the mode speaks to.
    pub(crate) fn endpoint(&self) -> String {
        let path = match self.mode {
            Mode::Chat => CHAT_PATH,
            Mode::Transcription => TRANSCRIPTIONS_PATH,
        };
        format!("{}{path}", self.address)
    }
}

/// Not empty, not too long, no control character.
fn is_clean(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= TEXT_CHARS_MAX
        && !text.chars().any(char::is_control)
}

/// A value a header can carry: visible ASCII and spaces.
fn is_header_value(text: &str) -> bool {
    is_clean(text)
        && text
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

/// An `https://` address with a host.
fn is_https(address: &str) -> bool {
    address
        .strip_prefix("https://")
        .is_some_and(|rest| is_header_value(rest) && !rest.contains(' '))
}

/// An `http://` address to this computer.
fn is_local_http(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("http://") else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or_default();
    let host = host_port
        .strip_prefix('[')
        .and_then(|bracketed| bracketed.split(']').next())
        .unwrap_or_else(|| host_port.split(':').next().unwrap_or_default());
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Secret {
        Secret::new("test-key".to_owned()).unwrap()
    }

    #[test]
    fn addresses_are_https_or_this_computer() {
        let base = OpenRouterSettings::new("a", "m/x", Mode::Chat, key()).unwrap();
        assert!(
            base.clone()
                .with_address("https://relay.example/v1/")
                .is_ok()
        );
        assert!(
            base.clone()
                .with_address("http://127.0.0.1:8080/v1")
                .is_ok()
        );
        assert!(base.clone().with_address("http://[::1]:8080").is_ok());
        assert!(base.clone().with_address("http://relay.example").is_err());
        assert!(base.with_address("ftp://relay.example").is_err());
    }

    #[test]
    fn the_key_is_never_shown() {
        let settings = OpenRouterSettings::new("a", "m/x", Mode::Chat, key()).unwrap();
        assert!(!format!("{settings:?}").contains("test-key"));
        assert!(OpenRouterSettings::new("", "m", Mode::Chat, key()).is_err());
        assert!(OpenRouterSettings::new("a", "m x", Mode::Chat, key()).is_err());
    }
}
