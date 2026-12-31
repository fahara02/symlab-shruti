//! Setting up an [`HttpJsonSettings`]: one checked method per choice. A value that cannot be
//! sent is refused when it is set, never when a clip is heard.

use shruti_core::DurationMs;

use super::settings::{
    AnswerPaths, Body, Field, HttpJsonSettings, Key, Sent, WORD_LIST_DEFAULT, WORD_LIST_MAX,
};
use crate::http::settings::{
    ANSWER_BYTES_DEFAULT, ANSWER_BYTES_MAX, CONNECT_TIMEOUT_DEFAULT_MS, CONNECT_TIMEOUT_MAX_MS,
    HttpSetupError, SOUND_BYTES_DEFAULT, SOUND_BYTES_MAX, Secret, check_plain_address,
    checked_address, is_header_name, is_header_value, within,
};

/// The longest name or value of a field, and the longest path into the answer.
const FIELD_CHARS_MAX: usize = 256;

impl HttpJsonSettings {
    /// A server at `url`, the whole address requests go to (such as
    /// `https://speech.example/transcribe`), with no query. The sound goes as a raw WAV body; no
    /// language, key, field or word list is sent; the answer's text is read at `text`.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAddress`].
    pub fn new(url: &str) -> Result<HttpJsonSettings, HttpSetupError> {
        Ok(HttpJsonSettings {
            url: checked_address(url)?,
            body: Body::RawWav,
            language: None,
            language_codes: Vec::new(),
            key: None,
            fields: Vec::new(),
            word_list: None,
            word_list_off: Vec::new(),
            word_list_max: WORD_LIST_DEFAULT,
            answer: AnswerPaths::new("text"),
            word_speaker: None,
            connect_timeout: DurationMs(CONNECT_TIMEOUT_DEFAULT_MS),
            plain_http: false,
            answer_bytes_max: ANSWER_BYTES_DEFAULT,
            sound_bytes_max: SOUND_BYTES_DEFAULT,
        })
    }

    /// How the sound is sent.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`] when the file's field or name cannot be sent.
    pub fn with_body(self, body: Body) -> Result<HttpJsonSettings, HttpSetupError> {
        if let Body::Multipart {
            file_field,
            file_name,
        } = &body
        {
            checked_name(file_field)?;
            checked_name(file_name)?;
        }
        Ok(HttpJsonSettings { body, ..self })
    }

    /// Sends the language under `name`, in the query or the form. Its code is the one given by
    /// [`HttpJsonSettings::with_language_code`], else the language's own code without region.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`].
    pub fn with_language(self, sent: Sent, name: &str) -> Result<HttpJsonSettings, HttpSetupError> {
        checked_name(name)?;
        Ok(HttpJsonSettings {
            language: Some((sent, name.to_owned())),
            ..self
        })
    }

    /// The provider's code for one of the dictation's languages, such as `en` → `eng`.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`].
    pub fn with_language_code(
        mut self,
        language: &str,
        code: &str,
    ) -> Result<HttpJsonSettings, HttpSetupError> {
        checked_name(language)?;
        checked_value(code)?;
        self.language_codes
            .retain(|(known, _)| !known.eq_ignore_ascii_case(language));
        self.language_codes
            .push((language.to_owned(), code.to_owned()));
        Ok(self)
    }

    /// Sends the key in the header `header`, written after `prefix` (such as `Authorization`
    /// with `Bearer `, or `x-api-key` with nothing).
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadHeader`] when the name is not a plain token or the prefix holds a
    /// character a header cannot carry.
    pub fn with_key(
        self,
        header: &str,
        prefix: &str,
        secret: Secret,
    ) -> Result<HttpJsonSettings, HttpSetupError> {
        let prefix_fits = prefix.is_empty() || is_header_value(prefix);
        if !is_header_name(header) || !prefix_fits {
            return Err(HttpSetupError::BadHeader);
        }
        let key = Key {
            header: header.to_owned(),
            prefix: prefix.to_owned(),
            secret,
        };
        Ok(HttpJsonSettings {
            key: Some(key),
            ..self
        })
    }

    /// A field sent with every request, such as `temperature=0`.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`].
    pub fn with_field(mut self, field: Field) -> Result<HttpJsonSettings, HttpSetupError> {
        checked_field(&field)?;
        self.fields.push((None, field));
        Ok(self)
    }

    /// A field sent only with requests in one language, such as a number format for English.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`].
    pub fn with_language_field(
        mut self,
        language: &str,
        field: Field,
    ) -> Result<HttpJsonSettings, HttpSetupError> {
        checked_name(language)?;
        checked_field(&field)?;
        self.fields.push((Some(language.to_owned()), field));
        Ok(self)
    }

    /// Sends the word list as a field repeated once per word, under `name`.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadField`].
    pub fn with_word_list(
        self,
        sent: Sent,
        name: &str,
    ) -> Result<HttpJsonSettings, HttpSetupError> {
        checked_name(name)?;
        Ok(HttpJsonSettings {
            word_list: Some((sent, name.to_owned())),
            ..self
        })
    }

    /// Sends no word list with requests in this language.
    #[must_use]
    pub fn without_word_list_for(mut self, language: &str) -> HttpJsonSettings {
        self.word_list_off.push(language.to_owned());
        self
    }

    /// Words of the word list sent at most.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 1 000.
    pub fn with_word_list_max(self, words: usize) -> Result<HttpJsonSettings, HttpSetupError> {
        let fits = (1..=WORD_LIST_MAX).contains(&words);
        if !fits {
            return Err(HttpSetupError::BadLimit);
        }
        Ok(HttpJsonSettings {
            word_list_max: words,
            ..self
        })
    }

    /// Where in the answer the text, the words and the flags are.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAnswerPath`] when a path is empty, too long or holds a space or a
    /// control character; [`HttpSetupError::BadField`] for an empty word type.
    pub fn with_answer(self, answer: AnswerPaths) -> Result<HttpJsonSettings, HttpSetupError> {
        if !answer.paths().all(|path| path_fits(path)) {
            return Err(HttpSetupError::BadAnswerPath);
        }
        checked_value(&answer.word_type_word)?;
        answer
            .word_type_spacing
            .as_deref()
            .map_or(Ok(()), checked_value)?;
        Ok(HttpJsonSettings { answer, ..self })
    }

    /// Where a word's speaker label is, read from each word of the answer's words (such as
    /// `speaker`, or `speaker_id`): the server's own diarization, passed through as speaker turns
    /// (`Recognise::hear_diarized`). Off unless set; the server is asked for it by a fixed field
    /// of its own ([`HttpJsonSettings::with_field`]). Labels are read only when the words are.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadAnswerPath`] when the path is empty, too long or holds a space or a
    /// control character.
    pub fn with_word_speaker(self, path: &str) -> Result<HttpJsonSettings, HttpSetupError> {
        if !path_fits(path) {
            return Err(HttpSetupError::BadAnswerPath);
        }
        Ok(HttpJsonSettings {
            word_speaker: Some(path.to_owned()),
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
    ) -> Result<HttpJsonSettings, HttpSetupError> {
        within(timeout.0, 1, CONNECT_TIMEOUT_MAX_MS)?;
        Ok(HttpJsonSettings {
            connect_timeout: timeout,
            ..self
        })
    }

    /// Allows plain `http://` to another computer. Plain `http://` to this computer is always
    /// allowed.
    #[must_use]
    pub fn allow_plain_http(self, allowed: bool) -> HttpJsonSettings {
        HttpJsonSettings {
            plain_http: allowed,
            ..self
        }
    }

    /// Bytes of an answer read at most; a longer answer is a broken one.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 64 MiB.
    pub fn with_answer_bytes_max(self, bytes: u64) -> Result<HttpJsonSettings, HttpSetupError> {
        within(bytes, 1, ANSWER_BYTES_MAX)?;
        Ok(HttpJsonSettings {
            answer_bytes_max: bytes,
            ..self
        })
    }

    /// Bytes of sound sent at most; a longer clip is refused before it is sent.
    ///
    /// # Errors
    ///
    /// [`HttpSetupError::BadLimit`] when it is 0 or above 1 GiB.
    pub fn with_sound_bytes_max(self, bytes: u64) -> Result<HttpJsonSettings, HttpSetupError> {
        within(bytes, 1, SOUND_BYTES_MAX)?;
        Ok(HttpJsonSettings {
            sound_bytes_max: bytes,
            ..self
        })
    }

    /// Checks the settings as a whole: plain `http://` goes to this computer only unless
    /// allowed, and nothing is to go in a form when the body is a raw WAV.
    pub(crate) fn check(&self) -> Result<(), HttpSetupError> {
        check_plain_address(&self.url, self.plain_http)?;
        if self.body != Body::RawWav {
            return Ok(());
        }
        let language = self.language.iter().map(|(sent, _)| *sent);
        let fields = self.fields.iter().map(|(_, field)| field.sent);
        let words = self.word_list.iter().map(|(sent, _)| *sent);
        if language
            .chain(fields)
            .chain(words)
            .any(|sent| sent == Sent::Form)
        {
            return Err(HttpSetupError::BadField);
        }
        Ok(())
    }
}

/// A path into the answer: not empty, of a sane length, no space and no control character.
fn path_fits(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= FIELD_CHARS_MAX
        && !path
            .chars()
            .any(|letter| letter.is_whitespace() || letter.is_control())
}

/// A name of a field, a file or a language: not empty, of a sane length, visible characters
/// only, and no quote, which would end it in a form.
fn checked_name(name: &str) -> Result<(), HttpSetupError> {
    let fits = !name.is_empty()
        && name.len() <= FIELD_CHARS_MAX
        && name
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'"');
    if fits {
        Ok(())
    } else {
        Err(HttpSetupError::BadField)
    }
}

/// A value of a field: not empty, of a sane length, no control character.
fn checked_value(value: &str) -> Result<(), HttpSetupError> {
    let fits =
        !value.is_empty() && value.len() <= FIELD_CHARS_MAX && !value.chars().any(char::is_control);
    if fits {
        Ok(())
    } else {
        Err(HttpSetupError::BadField)
    }
}

/// A fixed field's name and value.
fn checked_field(field: &Field) -> Result<(), HttpSetupError> {
    checked_name(&field.name)?;
    checked_value(&field.value)
}
