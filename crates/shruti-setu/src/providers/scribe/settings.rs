//! How a [`super::ScribeProvider`] reaches the service: the address, the model, the key, the
//! provider's name, the time it may take to connect, the sizes it sends and reads, and the key
//! terms it sends. Every value is checked when it is set.

use std::fmt;
use std::net::IpAddr;

use shruti_core::DurationMs;
use shruti_hear::{
    ANSWER_BYTES_DEFAULT, ANSWER_BYTES_MAX, CONNECT_TIMEOUT_DEFAULT_MS, CONNECT_TIMEOUT_MAX_MS,
    HttpSetupError, SOUND_BYTES_DEFAULT, SOUND_BYTES_MAX, Secret, SoundFormat,
};

/// The service's address.
pub const SCRIBE_ADDRESS: &str = "https://api.elevenlabs.io";

/// The path of batch speech to text, after the address.
pub const SCRIBE_PATH: &str = "/v1/speech-to-text";

/// The model asked for, unless set otherwise: the newest batch model.
pub const SCRIBE_MODEL_DEFAULT: &str = "scribe_v3";

/// The provider's name, unless set otherwise.
pub const SCRIBE_NAME_DEFAULT: &str = "scribe";

/// Key terms sent at most, unless set otherwise. The service bills a longer list as at least
/// 20 seconds of sound.
pub const SCRIBE_KEYTERMS_DEFAULT: usize = 100;

/// The most key terms the service takes.
pub const SCRIBE_KEYTERMS_MAX: usize = 1_000;

/// The sound formats batch speech to text takes, from its documentation: any common audio file,
/// Ogg and Opus listed (`docs/sankshep-providers.md`).
pub const SCRIBE_ACCEPTS: [SoundFormat; 2] = [SoundFormat::Pcm16, SoundFormat::OggOpus];

/// The longest model name or provider name.
const NAME_CHARS_MAX: usize = 128;

/// The longest address.
const ADDRESS_CHARS_MAX: usize = 2_048;

/// Everything a [`super::ScribeProvider`] needs to reach the service. Its `Debug` shows that a
/// key is set, never the key.
#[derive(Clone, PartialEq, Eq)]
pub struct ScribeSettings {
    pub(super) address: String,
    pub(super) model: String,
    pub(super) key: Secret,
    pub(super) name: String,
    pub(super) connect_timeout: DurationMs,
    pub(super) answer_bytes_max: u64,
    pub(super) sound_bytes_max: u64,
    pub(super) keyterms_max: usize,
    pub(super) accepts: Vec<SoundFormat>,
    pub(super) diarize: bool,
}

impl ScribeSettings {
    /// The service at its own address, with this key, the default model and limits.
    #[must_use]
    pub fn new(key: Secret) -> ScribeSettings {
        ScribeSettings {
            address: SCRIBE_ADDRESS.to_owned(),
            model: SCRIBE_MODEL_DEFAULT.to_owned(),
            key,
            name: SCRIBE_NAME_DEFAULT.to_owned(),
            connect_timeout: DurationMs(CONNECT_TIMEOUT_DEFAULT_MS),
            answer_bytes_max: ANSWER_BYTES_DEFAULT,
            sound_bytes_max: SOUND_BYTES_DEFAULT,
            keyterms_max: SCRIBE_KEYTERMS_DEFAULT,
            accepts: SCRIBE_ACCEPTS.to_vec(),
            diarize: false,
        }
    }

    /// Another address (such as a regional one, or a test server on this computer); the path
    /// is added to it. Plain `http://` is taken for this computer only.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAddress`] or [`HttpSetupError::PlainHttp`].
    pub fn with_address(self, address: &str) -> Result<ScribeSettings, HttpSetupError> {
        Ok(ScribeSettings {
            address: checked_address(address)?,
            ..self
        })
    }

    /// Another model.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadModel`] when it is empty, too long, or holds a control character.
    pub fn with_model(self, model: &str) -> Result<ScribeSettings, HttpSetupError> {
        if !is_name(model) {
            return Err(HttpSetupError::BadModel);
        }
        Ok(ScribeSettings {
            model: model.to_owned(),
            ..self
        })
    }

    /// Another name for the provider, as the router's settings name it.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`] when it is empty, too long, or holds a control character.
    pub fn with_name(self, name: &str) -> Result<ScribeSettings, HttpSetupError> {
        if !is_name(name) {
            return Err(HttpSetupError::BadField);
        }
        Ok(ScribeSettings {
            name: name.to_owned(),
            ..self
        })
    }

    /// Time to set up a connection, TLS included. The request's budget bounds it too.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above a minute.
    pub fn with_connect_timeout(
        self,
        timeout: DurationMs,
    ) -> Result<ScribeSettings, HttpSetupError> {
        within(timeout.0, 1, CONNECT_TIMEOUT_MAX_MS)?;
        Ok(ScribeSettings {
            connect_timeout: timeout,
            ..self
        })
    }

    /// Bytes of an answer read at most; a longer answer is a broken one.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 64 MiB.
    pub fn with_answer_bytes_max(self, bytes: u64) -> Result<ScribeSettings, HttpSetupError> {
        within(bytes, 1, ANSWER_BYTES_MAX)?;
        Ok(ScribeSettings {
            answer_bytes_max: bytes,
            ..self
        })
    }

    /// Bytes of sound sent at most; a longer clip is refused before it is sent.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 1 GiB.
    pub fn with_sound_bytes_max(self, bytes: u64) -> Result<ScribeSettings, HttpSetupError> {
        within(bytes, 1, SOUND_BYTES_MAX)?;
        Ok(ScribeSettings {
            sound_bytes_max: bytes,
            ..self
        })
    }

    /// Key terms sent at most; 0 sends none.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is above [`SCRIBE_KEYTERMS_MAX`].
    pub fn with_keyterms_max(self, terms: usize) -> Result<ScribeSettings, HttpSetupError> {
        if terms > SCRIBE_KEYTERMS_MAX {
            return Err(HttpSetupError::BadLimit);
        }
        Ok(ScribeSettings {
            keyterms_max: terms,
            ..self
        })
    }

    /// The same settings taking only these sound formats (PCM is always sent when a clip has
    /// no accepted compressed sound).
    #[must_use]
    pub fn with_accepts(self, accepts: &[SoundFormat]) -> ScribeSettings {
        ScribeSettings {
            accepts: accepts.to_vec(),
            ..self
        }
    }

    /// The sound formats this endpoint takes, as its documentation says: PCM (sent as WAV) and
    /// Opus in Ogg (`docs/sankshep-providers.md`). The Ogg file of a Sankshep part goes as it
    /// is when its format is listed here; any other clip goes as WAV.
    #[must_use]
    pub fn accepts(&self) -> &[SoundFormat] {
        &self.accepts
    }

    /// Asks the service to tell speakers apart (`diarize=true`), and passes the speaker of each
    /// word (`speaker_id`) through as speaker turns. Off unless set: a request without it is
    /// unchanged.
    #[must_use]
    pub fn with_diarize(self, diarize: bool) -> ScribeSettings {
        ScribeSettings { diarize, ..self }
    }

    /// Whether the service is asked to tell speakers apart.
    #[must_use]
    pub const fn diarize(&self) -> bool {
        self.diarize
    }

    /// The whole address requests go to.
    pub(super) fn endpoint(&self) -> String {
        format!("{}{SCRIBE_PATH}", self.address)
    }
}

impl fmt::Debug for ScribeSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScribeSettings")
            .field("model", &self.model)
            .field("key", &self.key)
            .field("name", &self.name)
            .field("connect_timeout", &self.connect_timeout)
            .field("answer_bytes_max", &self.answer_bytes_max)
            .field("sound_bytes_max", &self.sound_bytes_max)
            .field("keyterms_max", &self.keyterms_max)
            .field("diarize", &self.diarize)
            .finish_non_exhaustive()
    }
}

/// The address without a trailing `/`: `https://host[:port][/path]`, or plain `http://` to this
/// computer.
fn checked_address(address: &str) -> Result<String, HttpSetupError> {
    let trimmed = address.trim_end_matches('/');
    let (rest, plain) = match trimmed.strip_prefix("https://") {
        Some(rest) => (rest, false),
        None => (
            trimmed
                .strip_prefix("http://")
                .ok_or(HttpSetupError::BadAddress)?,
            true,
        ),
    };
    let host = host_of(rest);
    let fits = trimmed.len() <= ADDRESS_CHARS_MAX
        && !host.is_empty()
        && !rest.contains(['@', '?', '#', ' ', '\\'])
        && !rest.chars().any(char::is_control);
    if !fits {
        return Err(HttpSetupError::BadAddress);
    }
    if plain && !is_this_computer(host) {
        return Err(HttpSetupError::PlainHttp);
    }
    Ok(trimmed.to_owned())
}

/// The host of `host[:port][/path]`, without the port.
fn host_of(rest: &str) -> &str {
    let authority = rest.split('/').next().unwrap_or_default();
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or_default();
    }
    authority.split(':').next().unwrap_or_default()
}

/// Whether a host names this computer: `localhost`, or a loopback address.
fn is_this_computer(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// A name of a sane length with no control character.
fn is_name(text: &str) -> bool {
    !text.is_empty() && text.len() <= NAME_CHARS_MAX && !text.chars().any(char::is_control)
}

/// Checks that a time or a size is between `least` and `most`, both included.
fn within(value: u64, least: u64, most: u64) -> Result<(), HttpSetupError> {
    if (least..=most).contains(&value) {
        Ok(())
    } else {
        Err(HttpSetupError::BadLimit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> ScribeSettings {
        ScribeSettings::new(Secret::new("test-key".to_owned()).unwrap())
    }

    #[test]
    fn addresses_are_checked() {
        let near = settings().with_address("http://127.0.0.1:9/").unwrap();
        assert_eq!(near.endpoint(), "http://127.0.0.1:9/v1/speech-to-text");
        assert_eq!(
            settings().with_address("http://speech.example").err(),
            Some(HttpSetupError::PlainHttp)
        );
        for bad in [
            "speech.example",
            "https://",
            "https://a@b.example",
            "ftp://x.example",
        ] {
            assert_eq!(
                settings().with_address(bad).err(),
                Some(HttpSetupError::BadAddress)
            );
        }
    }

    #[test]
    fn limits_are_checked_and_the_key_never_shows() {
        assert!(
            settings()
                .with_keyterms_max(SCRIBE_KEYTERMS_MAX + 1)
                .is_err()
        );
        assert!(settings().with_answer_bytes_max(0).is_err());
        assert!(settings().with_connect_timeout(DurationMs(0)).is_err());
        assert!(settings().with_name("").is_err());
        let shown = format!("{:?}", settings());
        assert!(!shown.contains("test-key"));
    }
}
