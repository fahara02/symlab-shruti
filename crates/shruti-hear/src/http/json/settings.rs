//! How an [`crate::HttpJsonRecogniser`] talks to its server: the address, how the sound, the
//! language, the key, fixed fields and the word list are sent, and where in the answer the text
//! and words are. Every value is checked when it is set.

use std::fmt;

use shruti_core::DurationMs;

use crate::http::settings::Secret;

/// Words of the word list sent at most, unless set otherwise.
pub const WORD_LIST_DEFAULT: usize = 100;

/// The most words of the word list that can be set to be sent.
pub const WORD_LIST_MAX: usize = 1_000;

/// The file name sent with a multipart body, unless set otherwise: it says nothing of the sound.
const FILE_NAME_DEFAULT: &str = "audio.wav";

/// How the sound is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Body {
    /// The WAV file is the whole body, `Content-Type: audio/wav`; every field goes in the query.
    RawWav,
    /// A `multipart/form-data` form holding the WAV file under `file_field`, named `file_name`.
    Multipart {
        /// The form field of the file, such as `file`.
        file_field: String,
        /// The file's name; it should say nothing of the sound, such as `audio.wav`.
        file_name: String,
    },
}

impl Body {
    /// A multipart form with the file under `file_field`, named `audio.wav`.
    #[must_use]
    pub fn multipart(file_field: &str) -> Body {
        Body::Multipart {
            file_field: file_field.to_owned(),
            file_name: FILE_NAME_DEFAULT.to_owned(),
        }
    }
}

/// Where a value goes in the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sent {
    /// A query parameter of the address.
    Query,
    /// A text field of the multipart form.
    Form,
}

/// A fixed field sent with every request (or every request in one language).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Where it goes.
    pub sent: Sent,
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
}

impl Field {
    /// A query parameter.
    #[must_use]
    pub fn query(name: &str, value: &str) -> Field {
        Field {
            sent: Sent::Query,
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    /// A form field.
    #[must_use]
    pub fn form(name: &str, value: &str) -> Field {
        Field {
            sent: Sent::Form,
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }
}

/// Where in the JSON answer each value is, as dot paths (`result.text`, `words`, `0.text`; a
/// number steps into an array). Paths inside a word are read from the word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerPaths {
    /// The text. Required, unless the silence flag is set.
    pub text: String,
    /// The array of words; `None`: no words are read.
    pub words: Option<String>,
    /// A word's text.
    pub word_text: String,
    /// A word's type; `None`: every element is a word.
    pub word_type: Option<String>,
    /// The type that means a word (pieces of one word between spacings are joined).
    pub word_type_word: String,
    /// The type that separates words; `None`: every word element is a word of its own. Other
    /// types (such as sound events) are skipped.
    pub word_type_spacing: Option<String>,
    /// A word's confidence, from 0 to 1.
    pub word_confidence: Option<String>,
    /// A word's log-probability (natural logarithm); its confidence is `exp(logprob)`. Read only
    /// when `word_confidence` is `None`.
    pub word_logprob: Option<String>,
    /// When a word begins, in seconds from the start of the clip.
    pub word_start: Option<String>,
    /// When a word ends, in seconds.
    pub word_end: Option<String>,
    /// A flag that says the text is provisional.
    pub provisional: Option<String>,
    /// A flag that says nothing was heard.
    pub silence: Option<String>,
}

impl AnswerPaths {
    /// Text at `text`; no words, no flags; a word's text, when words are set, at `text`, and the
    /// word type `word`.
    #[must_use]
    pub fn new(text: &str) -> AnswerPaths {
        AnswerPaths {
            text: text.to_owned(),
            words: None,
            word_text: "text".to_owned(),
            word_type: None,
            word_type_word: "word".to_owned(),
            word_type_spacing: None,
            word_confidence: None,
            word_logprob: None,
            word_start: None,
            word_end: None,
            provisional: None,
            silence: None,
        }
    }

    /// Every path set, for checking.
    pub(super) fn paths(&self) -> impl Iterator<Item = &String> {
        let optional = [
            &self.words,
            &self.word_type,
            &self.word_confidence,
            &self.word_logprob,
            &self.word_start,
            &self.word_end,
            &self.provisional,
            &self.silence,
        ];
        [&self.text, &self.word_text]
            .into_iter()
            .chain(optional.into_iter().flatten())
    }
}

/// The key and the header that carries it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key {
    /// The header's name, such as `Authorization`.
    pub header: String,
    /// Written before the key, such as `Bearer `; may be empty.
    pub prefix: String,
    /// The key.
    pub secret: Secret,
}

impl fmt::Debug for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Key")
            .field("header", &self.header)
            .field("secret", &self.secret)
            .finish_non_exhaustive()
    }
}

/// Everything an [`crate::HttpJsonRecogniser`] needs to reach its server and read its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpJsonSettings {
    pub(crate) url: String,
    pub(crate) body: Body,
    pub(crate) language: Option<(Sent, String)>,
    pub(crate) language_codes: Vec<(String, String)>,
    pub(crate) key: Option<Key>,
    pub(crate) fields: Vec<(Option<String>, Field)>,
    pub(crate) word_list: Option<(Sent, String)>,
    pub(crate) word_list_off: Vec<String>,
    pub(crate) word_list_max: usize,
    pub(crate) answer: AnswerPaths,
    /// A word's speaker label, read from each word when set: the recogniser's diarization,
    /// passed through as speaker turns.
    pub(crate) word_speaker: Option<String>,
    pub(crate) connect_timeout: DurationMs,
    pub(crate) plain_http: bool,
    pub(crate) answer_bytes_max: u64,
    pub(crate) sound_bytes_max: u64,
}
