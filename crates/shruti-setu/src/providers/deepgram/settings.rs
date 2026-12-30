//! How a [`super::DeepgramProvider`] reaches Deepgram: the address, the model, the key, the time
//! it may take to connect, the bytes of an answer it reads and the key terms it sends. Every
//! value is checked when it is set, so a provider is never made from settings it cannot send.

use std::net::IpAddr;

use shruti_hear::{HttpSetupError, Secret, SoundFormat};

/// Deepgram's pre-recorded transcription address.
pub const DEEPGRAM_ADDRESS: &str = "https://api.deepgram.com/v1/listen";

/// The model asked for unless set otherwise: Deepgram's newest model for pre-recorded sound.
pub const DEEPGRAM_MODEL: &str = "nova-3";

/// The provider's name unless set otherwise.
pub const DEEPGRAM_NAME: &str = "deepgram";

/// The most key terms Deepgram takes in one request (`keyterm`, repeated).
pub const DEEPGRAM_KEYTERMS_MAX: usize = 100;

/// Characters of all key terms sent together. Deepgram takes at most 500 tokens across the key
/// terms of a request; this many characters stay under that for ordinary words.
pub const DEEPGRAM_KEYTERM_CHARS_MAX: usize = 1_000;

/// Time to set up a connection, TLS included, unless set otherwise.
pub const DEEPGRAM_CONNECT_DEFAULT_MS: u64 = 5_000;

/// The longest time to connect that can be set: a minute.
pub const DEEPGRAM_CONNECT_MAX_MS: u64 = 60_000;

/// Bytes of an answer read, unless set otherwise. An answer is a few kilobytes of JSON.
pub const DEEPGRAM_ANSWER_BYTES_DEFAULT: u64 = 1_048_576;

/// The most bytes of an answer that can be set to be read: 64 MiB.
pub const DEEPGRAM_ANSWER_BYTES_MAX: u64 = 67_108_864;

/// The sound formats pre-recorded transcription takes, from its documentation: WAV and Ogg
/// with Opus among them (`docs/sankshep-providers.md`).
pub const DEEPGRAM_ACCEPTS: [SoundFormat; 2] = [SoundFormat::Pcm16, SoundFormat::OggOpus];

/// The longest address.
const ADDRESS_CHARS_MAX: usize = 2_048;

/// The longest model name or provider name.
const NAME_CHARS_MAX: usize = 64;

/// The prefix of a model that takes key terms.
const KEYTERM_MODEL_PREFIX: &str = "nova-3";

/// Everything a [`super::DeepgramProvider`] needs to reach Deepgram. Its `Debug` shows the key
/// as redacted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepgramSettings {
    pub(super) address: String,
    pub(super) model: String,
    pub(super) name: String,
    pub(super) key: Secret,
    pub(super) connect_timeout_ms: u64,
    pub(super) answer_bytes_max: u64,
    pub(super) keyterms_max: usize,
    pub(super) smart_format: bool,
    pub(super) accepts: Vec<SoundFormat>,
    pub(super) diarize_model: Option<String>,
}

impl DeepgramSettings {
    /// Settings for Deepgram's own address and newest model, with this key, smart formatting
    /// on and up to [`DEEPGRAM_KEYTERMS_MAX`] key terms.
    #[must_use]
    pub fn new(key: Secret) -> DeepgramSettings {
        DeepgramSettings {
            address: DEEPGRAM_ADDRESS.to_owned(),
            model: DEEPGRAM_MODEL.to_owned(),
            name: DEEPGRAM_NAME.to_owned(),
            key,
            connect_timeout_ms: DEEPGRAM_CONNECT_DEFAULT_MS,
            answer_bytes_max: DEEPGRAM_ANSWER_BYTES_DEFAULT,
            keyterms_max: DEEPGRAM_KEYTERMS_MAX,
            smart_format: true,
            accepts: DEEPGRAM_ACCEPTS.to_vec(),
            diarize_model: None,
        }
    }

    /// The same settings asking Deepgram to tell speakers apart with this diarization model
    /// (`diarize_model`, such as `latest`, `v1` or `v2`; its deprecated `diarize=true` is never
    /// sent), the speaker of each word (`speaker`, with `speaker_confidence`) passed through as
    /// speaker turns. Off unless set: a request without it is unchanged.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadModel`] when it is empty, too long, or holds a character other
    /// than a letter, a digit, `-`, `_` or `.`.
    pub fn with_diarize_model(mut self, model: &str) -> Result<DeepgramSettings, HttpSetupError> {
        let fits = (1..=NAME_CHARS_MAX).contains(&model.len())
            && model
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
        if !fits {
            return Err(HttpSetupError::BadModel);
        }
        self.diarize_model = Some(model.to_owned());
        Ok(self)
    }

    /// The diarization model asked for, when speakers are told apart.
    #[must_use]
    pub fn diarize_model(&self) -> Option<&str> {
        self.diarize_model.as_deref()
    }

    /// The same settings with another address, such as a test server's: `https://`, or plain
    /// `http://` to this computer only; no query, fragment or user name.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAddress`], or [`HttpSetupError::PlainHttp`] for plain `http://` to
    /// another computer.
    pub fn with_address(mut self, address: &str) -> Result<DeepgramSettings, HttpSetupError> {
        check_address(address)?;
        address.clone_into(&mut self.address);
        Ok(self)
    }

    /// The same settings with another model, such as `nova-2`.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadModel`] when it is empty, too long, or holds a character other
    /// than a letter, a digit, `-`, `_` or `.`.
    pub fn with_model(mut self, model: &str) -> Result<DeepgramSettings, HttpSetupError> {
        let fits = (1..=NAME_CHARS_MAX).contains(&model.len())
            && model
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
        if !fits {
            return Err(HttpSetupError::BadModel);
        }
        model.clone_into(&mut self.model);
        Ok(self)
    }

    /// The same settings with another provider name, for a router with two Deepgram providers.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`] when it is empty, too long or holds a control character.
    pub fn with_name(mut self, name: &str) -> Result<DeepgramSettings, HttpSetupError> {
        let fits =
            (1..=NAME_CHARS_MAX).contains(&name.len()) && !name.chars().any(char::is_control);
        if !fits {
            return Err(HttpSetupError::BadField);
        }
        name.clone_into(&mut self.name);
        Ok(self)
    }

    /// The same settings with another time to connect, TLS included.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] for 0 or above [`DEEPGRAM_CONNECT_MAX_MS`].
    pub fn with_connect_timeout_ms(mut self, ms: u64) -> Result<DeepgramSettings, HttpSetupError> {
        if !(1..=DEEPGRAM_CONNECT_MAX_MS).contains(&ms) {
            return Err(HttpSetupError::BadLimit);
        }
        self.connect_timeout_ms = ms;
        Ok(self)
    }

    /// The same settings reading at most `bytes` of an answer; a longer answer is broken.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] for 0 or above [`DEEPGRAM_ANSWER_BYTES_MAX`].
    pub fn with_answer_bytes_max(mut self, bytes: u64) -> Result<DeepgramSettings, HttpSetupError> {
        if !(1..=DEEPGRAM_ANSWER_BYTES_MAX).contains(&bytes) {
            return Err(HttpSetupError::BadLimit);
        }
        self.answer_bytes_max = bytes;
        Ok(self)
    }

    /// The same settings sending at most `count` key terms, never above
    /// [`DEEPGRAM_KEYTERMS_MAX`]; 0 sends none.
    #[must_use]
    pub fn with_keyterms_max(mut self, count: usize) -> DeepgramSettings {
        self.keyterms_max = count.min(DEEPGRAM_KEYTERMS_MAX);
        self
    }

    /// The same settings taking only these sound formats (PCM is always sent when a clip has
    /// no accepted compressed sound).
    #[must_use]
    pub fn with_accepts(mut self, accepts: &[SoundFormat]) -> DeepgramSettings {
        self.accepts = accepts.to_vec();
        self
    }

    /// The sound formats this endpoint takes, as its documentation says: PCM (sent as WAV) and
    /// Opus in Ogg (`docs/sankshep-providers.md`). The Ogg file of a Sankshep part goes as it
    /// is when its format is listed here; any other clip goes as WAV.
    #[must_use]
    pub fn accepts(&self) -> &[SoundFormat] {
        &self.accepts
    }

    /// The same settings with smart formatting (punctuation, numbers, dates) on or off.
    #[must_use]
    pub const fn with_smart_format(mut self, on: bool) -> DeepgramSettings {
        self.smart_format = on;
        self
    }

    /// The most key terms sent: the setting for a model that takes them (the `nova-3` family),
    /// 0 for any other.
    #[must_use]
    pub fn keyterms_sent(&self) -> usize {
        if self.model.starts_with(KEYTERM_MODEL_PREFIX) {
            self.keyterms_max
        } else {
            0
        }
    }
}

/// Checks an address: `https://` to any host, plain `http://` to this computer only.
fn check_address(address: &str) -> Result<(), HttpSetupError> {
    let clean = address.len() <= ADDRESS_CHARS_MAX
        && !address
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || "?#@".contains(ch));
    if !clean {
        return Err(HttpSetupError::BadAddress);
    }
    if let Some(rest) = address.strip_prefix("https://") {
        return if host_of(rest).is_empty() {
            Err(HttpSetupError::BadAddress)
        } else {
            Ok(())
        };
    }
    let rest = address
        .strip_prefix("http://")
        .ok_or(HttpSetupError::BadAddress)?;
    let host = host_of(rest);
    if host.is_empty() {
        return Err(HttpSetupError::BadAddress);
    }
    let local = host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if local {
        Ok(())
    } else {
        Err(HttpSetupError::PlainHttp)
    }
}

/// The host of an address after its scheme: before any path and port, without brackets.
fn host_of(rest: &str) -> &str {
    let authority = rest.split('/').next().unwrap_or_default();
    match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> DeepgramSettings {
        DeepgramSettings::new(Secret::new("test-key".to_owned()).unwrap())
    }

    #[test]
    fn addresses_are_checked() {
        assert!(
            settings()
                .with_address("https://speech.example/v1/listen")
                .is_ok()
        );
        assert!(
            settings()
                .with_address("http://127.0.0.1:9/v1/listen")
                .is_ok()
        );
        assert!(settings().with_address("http://[::1]:9/v1/listen").is_ok());
        assert!(settings().with_address("http://localhost:9").is_ok());
        let plain = settings().with_address("http://speech.example/v1/listen");
        assert_eq!(plain, Err(HttpSetupError::PlainHttp));
        for bad in [
            "ftp://x",
            "https://",
            "https://x/?a=b",
            "https://u@x",
            "https://x y",
        ] {
            assert_eq!(
                settings().with_address(bad),
                Err(HttpSetupError::BadAddress),
                "{bad}"
            );
        }
    }

    #[test]
    fn key_terms_go_to_models_that_take_them() {
        assert_eq!(settings().keyterms_sent(), DEEPGRAM_KEYTERMS_MAX);
        assert_eq!(
            settings().with_keyterms_max(500).keyterms_sent(),
            DEEPGRAM_KEYTERMS_MAX
        );
        assert_eq!(settings().with_model("nova-2").unwrap().keyterms_sent(), 0);
        assert_eq!(
            settings().with_model("bad model"),
            Err(HttpSetupError::BadModel)
        );
        assert!(!format!("{:?}", settings()).contains("test-key"));
    }
}
