//! The config of a recogniser of `kind = "http-json"`: any server that takes a WAV file and
//! answers JSON, set up in the file rather than written ([`shruti_hear::HttpJsonSettings`]). The
//! key comes from an environment variable the file names; no secret is in the file.
//!
//! ```toml
//! [recognisers.cloud]
//! kind = "http-json"
//! url = "https://speech.example/v1/speech-to-text"
//! key_env = "SPEECH_KEY"
//! key_header = "x-api-key"          # default "Authorization"
//! key_prefix = ""                    # default "Bearer " with Authorization, else ""
//! body = "multipart"                 # or "raw" (the default): the WAV is the whole body
//! file_field = "file"                # multipart only; default "file"
//! language = { sent = "form", name = "language_code" }   # left out: not sent
//! language_codes = { en = "eng" }
//! fields = [{ sent = "form", name = "model_id", value = "model-name" }]
//! language_fields = { en = [{ sent = "form", name = "numbers_format", value = "digits" }] }
//! word_list = { sent = "form", name = "keyterms" }        # left out: not sent
//! word_list_off = ["bn"]
//! answer = { text = "text", words = "words", word_type = "type",
//!            word_type_spacing = "spacing", word_logprob = "logprob" }
//! ```
//!
//! `answer.word_speaker` (such as `"speaker_id"`) reads each word's speaker label: the server's
//! own diarization, passed through as speaker turns for the speakers of `[kantha]`. Off unless
//! set; ask the server for it with a fixed field (`fields`).

use std::collections::BTreeMap;

use serde::Deserialize;
use shruti_hear::{AnswerPaths, Body, Field, HttpJsonRecogniser, HttpJsonSettings, Secret, Sent};

use crate::worlds::MakerPlan;

/// One `[recognisers.<name>]` of `kind = "http-json"`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpJsonSection {
    url: String,
    key_env: Option<String>,
    key_header: Option<String>,
    key_prefix: Option<String>,
    #[serde(default)]
    body: BodyName,
    file_field: Option<String>,
    file_name: Option<String>,
    language: Option<Named>,
    #[serde(default)]
    language_codes: BTreeMap<String, String>,
    #[serde(default)]
    fields: Vec<FieldSection>,
    #[serde(default)]
    language_fields: BTreeMap<String, Vec<FieldSection>>,
    word_list: Option<Named>,
    #[serde(default)]
    word_list_off: Vec<String>,
    word_list_max: Option<usize>,
    answer: Option<AnswerSection>,
    #[serde(default)]
    allow_plain_http: bool,
    /// Whether it reads live words for profiles that show them.
    #[serde(default)]
    pub live: bool,
}

/// How the sound is sent.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum BodyName {
    /// The WAV is the whole body.
    #[default]
    Raw,
    /// A multipart form.
    Multipart,
}

/// Where a value goes.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SentName {
    /// A query parameter.
    Query,
    /// A form field.
    Form,
}

/// A value's place and name.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    sent: SentName,
    name: String,
}

/// A fixed field.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldSection {
    sent: SentName,
    name: String,
    value: String,
}

/// Paths into the answer; each left out keeps the default of [`AnswerPaths::new`].
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerSection {
    text: Option<String>,
    words: Option<String>,
    word_text: Option<String>,
    word_type: Option<String>,
    word_type_word: Option<String>,
    word_type_spacing: Option<String>,
    word_confidence: Option<String>,
    word_logprob: Option<String>,
    word_start: Option<String>,
    word_end: Option<String>,
    provisional: Option<String>,
    silence: Option<String>,
    word_speaker: Option<String>,
}

/// The header that carries the key when the file names none.
const KEY_HEADER_DEFAULT: &str = "Authorization";

/// The settings of a section, checked by making the recogniser once. `environment` gives the
/// key's variable. Problems name the setting, never a secret.
///
/// # Errors
///
/// A readable problem.
pub fn settings_of(
    section: &HttpJsonSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<HttpJsonSettings, String> {
    let mut settings = HttpJsonSettings::new(&section.url).map_err(shown("url"))?;
    settings = settings
        .with_body(body_of(section))
        .map_err(shown("body"))?;
    if let Some(Named { sent, name }) = &section.language {
        settings = settings
            .with_language(sent_of(*sent), name)
            .map_err(shown("language"))?;
    }
    for (language, code) in &section.language_codes {
        settings = settings
            .with_language_code(language, code)
            .map_err(shown("language_codes"))?;
    }
    settings = with_fields(settings, section).map_err(shown("fields"))?;
    if let Some(Named { sent, name }) = &section.word_list {
        settings = settings
            .with_word_list(sent_of(*sent), name)
            .map_err(shown("word_list"))?;
    }
    for language in &section.word_list_off {
        settings = settings.without_word_list_for(language);
    }
    if let Some(words) = section.word_list_max {
        settings = settings
            .with_word_list_max(words)
            .map_err(shown("word_list_max"))?;
    }
    settings = with_answer(settings, section)?;
    settings = with_key(settings, section, environment)?;
    settings = settings.allow_plain_http(section.allow_plain_http);
    let _usable = HttpJsonRecogniser::new(settings.clone()).map_err(shown("recogniser"))?;
    Ok(settings)
}

impl HttpJsonSection {
    /// Where a word's speaker label is, when the section reads speakers.
    #[must_use]
    pub fn word_speaker(&self) -> Option<&str> {
        self.answer.as_ref()?.word_speaker.as_deref()
    }
}

/// The plan of a section: its settings, checked, and whether it reads live words.
///
/// # Errors
///
/// A readable problem, as [`settings_of`].
pub fn plan(
    section: &HttpJsonSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<MakerPlan, String> {
    let settings = settings_of(section, environment)?;
    Ok(MakerPlan::HttpJson(Box::new(settings), section.live))
}

/// The settings with the answer's paths, and a word's speaker label when the section reads it.
fn with_answer(
    settings: HttpJsonSettings,
    section: &HttpJsonSection,
) -> Result<HttpJsonSettings, String> {
    let answer = section
        .answer
        .as_ref()
        .map(answer_of)
        .unwrap_or_else(|| AnswerPaths::new("text"));
    let settings = settings.with_answer(answer).map_err(shown("answer"))?;
    match section.word_speaker() {
        Some(path) => settings
            .with_word_speaker(path)
            .map_err(shown("answer.word_speaker")),
        None => Ok(settings),
    }
}

/// A setup problem, named by the setting it came from.
fn shown(what: &'static str) -> impl Fn(shruti_hear::HttpSetupError) -> String {
    move |why| format!("{what}: {why}")
}

/// The body the section names.
fn body_of(section: &HttpJsonSection) -> Body {
    match section.body {
        BodyName::Raw => Body::RawWav,
        BodyName::Multipart => Body::Multipart {
            file_field: section
                .file_field
                .clone()
                .unwrap_or_else(|| "file".to_owned()),
            file_name: section
                .file_name
                .clone()
                .unwrap_or_else(|| "audio.wav".to_owned()),
        },
    }
}

/// The fixed fields, for all languages and per language.
fn with_fields(
    mut settings: HttpJsonSettings,
    section: &HttpJsonSection,
) -> Result<HttpJsonSettings, shruti_hear::HttpSetupError> {
    for field in &section.fields {
        settings = settings.with_field(field_of(field))?;
    }
    for (language, fields) in &section.language_fields {
        for field in fields {
            settings = settings.with_language_field(language, field_of(field))?;
        }
    }
    Ok(settings)
}

/// The key from its environment variable, in its header.
fn with_key(
    settings: HttpJsonSettings,
    section: &HttpJsonSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<HttpJsonSettings, String> {
    let Some(variable) = &section.key_env else {
        return Ok(settings);
    };
    let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
    let key = Secret::new(key).map_err(|why| format!("key_env: {why}"))?;
    let header = section.key_header.as_deref().unwrap_or(KEY_HEADER_DEFAULT);
    let prefix = section.key_prefix.clone().unwrap_or_else(|| {
        let bearer = header.eq_ignore_ascii_case(KEY_HEADER_DEFAULT);
        if bearer {
            "Bearer ".to_owned()
        } else {
            String::new()
        }
    });
    settings
        .with_key(header, &prefix, key)
        .map_err(|why| format!("key_header: {why}"))
}

/// A fixed field.
fn field_of(field: &FieldSection) -> Field {
    Field {
        sent: sent_of(field.sent),
        name: field.name.clone(),
        value: field.value.clone(),
    }
}

/// Where a value goes.
const fn sent_of(sent: SentName) -> Sent {
    match sent {
        SentName::Query => Sent::Query,
        SentName::Form => Sent::Form,
    }
}

/// The answer's paths, defaults where the section names none.
fn answer_of(section: &AnswerSection) -> AnswerPaths {
    let base = AnswerPaths::new(section.text.as_deref().unwrap_or("text"));
    AnswerPaths {
        words: section.words.clone(),
        word_text: section.word_text.clone().unwrap_or(base.word_text.clone()),
        word_type: section.word_type.clone(),
        word_type_word: section
            .word_type_word
            .clone()
            .unwrap_or(base.word_type_word.clone()),
        word_type_spacing: section.word_type_spacing.clone(),
        word_confidence: section.word_confidence.clone(),
        word_logprob: section.word_logprob.clone(),
        word_start: section.word_start.clone(),
        word_end: section.word_end.clone(),
        provisional: section.provisional.clone(),
        silence: section.silence.clone(),
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(text: &str) -> HttpJsonSection {
        toml::from_str(text).unwrap()
    }

    // covers: REQ-SERVE-019
    #[test]
    fn a_multipart_section_becomes_its_settings() {
        let section = section(
            r#"
            url = "https://speech.example/v1/speech-to-text"
            key_env = "SPEECH_KEY"
            key_header = "x-api-key"
            body = "multipart"
            language = { sent = "form", name = "language_code" }
            language_codes = { en = "eng" }
            fields = [{ sent = "form", name = "model_id", value = "model-one" }]
            word_list = { sent = "form", name = "keyterms" }
            word_list_off = ["bn"]
            answer = { words = "words", word_type = "type", word_type_spacing = "spacing" }
            [[language_fields.en]]
            sent = "form"
            name = "numbers_format"
            value = "digits"
            "#,
        );
        let environment = |name: &str| (name == "SPEECH_KEY").then(|| "secret-value".to_owned());
        let settings = settings_of(&section, &environment).unwrap();
        let shown = format!("{settings:?}");
        assert!(!shown.contains("secret-value"));
        assert!(shown.contains("keyterms") && shown.contains("eng"));
    }

    // covers: REQ-SERVE-019
    #[test]
    fn problems_name_the_setting() {
        let raw_with_form = section(
            r#"
            url = "https://speech.example/x"
            fields = [{ sent = "form", name = "model_id", value = "m" }]
            "#,
        );
        let problem = settings_of(&raw_with_form, &|_| None).unwrap_err();
        assert!(problem.starts_with("recogniser"), "{problem}");
        let missing_key = section(
            r#"
            url = "https://speech.example/x"
            key_env = "NOT_SET"
            "#,
        );
        assert_eq!(
            settings_of(&missing_key, &|_| None).unwrap_err(),
            "key_env: NOT_SET is not set"
        );
        assert!(toml::from_str::<HttpJsonSection>("url = \"x\"\nunknown = 1").is_err());
    }
}
