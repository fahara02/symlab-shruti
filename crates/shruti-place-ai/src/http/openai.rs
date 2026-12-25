//! Models behind the OpenAI-compatible chat completions interface
//! (`POST {address}/v1/chat/completions`): hosted ones, and local servers such as vLLM,
//! llama.cpp's server or Ollama. The answer's schema goes in `response_format` as a strict
//! `json_schema`; a server that only knows JSON mode can be asked for `json_object` instead.
//! Only an answer that ended by itself (`finish_reason` `stop`) is read.

use std::fmt;
use std::time::Instant;

use serde_json::{Value as Json, json};

use super::Exchange;
use super::settings::{ModelSettings, SetupError};
use crate::failure::AiFailure;
use crate::placer::Model;
use crate::question::{ModelQuestion, SCHEMA_NAME};

/// The path of the chat completions interface, after the base address.
pub const CHAT_COMPLETIONS_PATH: &str = "/v1/chat/completions";

/// How the answer's form is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnswerFormat {
    /// `response_format: {type: json_schema, json_schema: {strict: true, schema}}`: the server
    /// holds the model to the schema.
    #[default]
    Schema,
    /// `response_format: {type: json_object}`: JSON only, the schema in the prompt. For servers
    /// without structured output; the answer is still checked against the schema here.
    JsonObject,
}

/// A model behind an OpenAI-compatible chat completions interface.
///
/// ```no_run
/// use shruti_place_ai::{OpenAiModel, CHAT_COMPLETIONS_PATH, ModelSettings};
///
/// # fn main() -> Result<(), shruti_place_ai::SetupError> {
/// let settings = ModelSettings::new("http://127.0.0.1:8000", CHAT_COMPLETIONS_PATH, "local")?;
/// let model = OpenAiModel::new(settings)?;
/// # Ok(())
/// # }
/// ```
pub struct OpenAiModel {
    exchange: Exchange,
    format: AnswerFormat,
}

impl OpenAiModel {
    /// A model reached with these settings. Nothing is sent until the first question.
    ///
    /// # Errors
    ///
    /// [`SetupError::PlainHttp`] when the settings send plain `http://` to another computer
    /// without allowing it.
    pub fn new(settings: ModelSettings) -> Result<OpenAiModel, SetupError> {
        Ok(OpenAiModel {
            exchange: Exchange::new(settings)?,
            format: AnswerFormat::Schema,
        })
    }

    /// How the answer's form is asked for.
    #[must_use]
    pub fn with_format(self, format: AnswerFormat) -> OpenAiModel {
        OpenAiModel { format, ..self }
    }

    /// The request body for a question.
    fn body(&self, question: &ModelQuestion) -> Json {
        let settings = &self.exchange.settings;
        let (system, response_format) = match self.format {
            AnswerFormat::Schema => (
                question.system().to_owned(),
                json!({
                    "type": "json_schema",
                    "json_schema": {
                        "name": SCHEMA_NAME,
                        "strict": true,
                        "schema": question.schema()
                    }
                }),
            ),
            AnswerFormat::JsonObject => (
                format!(
                    "{}\nThe JSON schema of the answer: {}",
                    question.system(),
                    question.schema()
                ),
                json!({ "type": "json_object" }),
            ),
        };
        let mut body = json!({
            "model": settings.model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": question.user() }
            ],
            "response_format": response_format,
            "stream": false,
        });
        if let (Some(tokens), Some(object)) = (settings.max_tokens, body.as_object_mut()) {
            let _previous = object.insert("max_tokens".to_owned(), json!(tokens));
        }
        body
    }
}

impl Model for OpenAiModel {
    fn ask(&mut self, question: &ModelQuestion, deadline: Instant) -> Result<String, AiFailure> {
        let mut headers = Vec::new();
        if let Some(key) = &self.exchange.settings.key {
            headers.push(("Authorization", format!("Bearer {}", key.reveal())));
        }
        let answer = self
            .exchange
            .post(&self.body(question), &headers, deadline)?;
        text_of(&answer)
    }
}

impl fmt::Debug for OpenAiModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenAiModel")
            .field("settings", &self.exchange.settings)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

/// The answer text of a chat completion: the first choice's content, when it ended by itself.
fn text_of(answer: &Json) -> Result<String, AiFailure> {
    let choice = answer
        .get("choices")
        .and_then(Json::as_array)
        .and_then(|choices| choices.first())
        .ok_or(AiFailure::Broken)?;
    let message = choice.get("message").ok_or(AiFailure::Broken)?;
    if message
        .get("refusal")
        .is_some_and(|refusal| !refusal.is_null())
    {
        return Err(AiFailure::Refused);
    }
    match choice.get("finish_reason").and_then(Json::as_str) {
        Some("stop") | None => {}
        Some("content_filter") => return Err(AiFailure::Refused),
        Some(_) => return Err(AiFailure::Broken),
    }
    message
        .get("content")
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or(AiFailure::Broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finished_answer_is_read() {
        let done = json!({"choices": [{"finish_reason": "stop",
            "message": {"role": "assistant", "content": "{}", "refusal": null}}]});
        assert_eq!(text_of(&done).as_deref(), Ok("{}"));
        let refused = json!({"choices": [{"finish_reason": "stop",
            "message": {"content": null, "refusal": "no"}}]});
        assert_eq!(text_of(&refused), Err(AiFailure::Refused));
        let cut = json!({"choices": [{"finish_reason": "length", "message": {"content": "{"}}]});
        assert_eq!(text_of(&cut), Err(AiFailure::Broken));
        assert_eq!(text_of(&json!({"choices": []})), Err(AiFailure::Broken));
    }
}
