//! Claude, through Anthropic's Messages API (`POST /v1/messages`). The answer's schema goes in
//! `output_config.format` as a `json_schema`, so the model's text is JSON that follows it. Only
//! an answer that ended by itself (`stop_reason` `end_turn`) is read; its last text block is the
//! answer. A refusal is [`AiFailure::Refused`]; an answer cut short is [`AiFailure::Broken`].

use std::fmt;
use std::time::Instant;

use serde_json::{Map, Value as Json, json};

use super::Exchange;
use super::settings::{ModelSettings, Secret, SetupError};
use crate::failure::AiFailure;
use crate::placer::Model;
use crate::question::ModelQuestion;

/// The address of Anthropic's API.
pub const ANTHROPIC_ADDRESS: &str = "https://api.anthropic.com";

/// The path of the Messages API.
pub const ANTHROPIC_PATH: &str = "/v1/messages";

/// The model asked unless set otherwise: the one Anthropic's model overview recommends to start
/// with (December 2026).
pub const ANTHROPIC_MODEL_DEFAULT: &str = "claude-opus-5-6";

/// The API version sent in `anthropic-version`.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";

/// Tokens the model may write unless set otherwise. Thinking counts toward it, so it leaves
/// room for thinking beside an answer of a few hundred tokens.
pub const ANTHROPIC_MAX_TOKENS_DEFAULT: u32 = 16_000;

/// Claude as a placement model.
///
/// ```no_run
/// use shruti_place_ai::{AnthropicModel, Secret};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let key = Secret::new("key the host read from its own store".to_owned())?;
/// let model = AnthropicModel::new(AnthropicModel::settings(key)?)?.with_effort(Some("low"));
/// # Ok(())
/// # }
/// ```
pub struct AnthropicModel {
    exchange: Exchange,
    effort: Option<String>,
}

impl AnthropicModel {
    /// Settings for Anthropic's API with this key and [`ANTHROPIC_MODEL_DEFAULT`].
    ///
    /// # Errors
    ///
    /// None in practice: the address and model are fixed and valid.
    pub fn settings(key: Secret) -> Result<ModelSettings, SetupError> {
        Ok(
            ModelSettings::new(ANTHROPIC_ADDRESS, ANTHROPIC_PATH, ANTHROPIC_MODEL_DEFAULT)?
                .with_key(key),
        )
    }

    /// A model reached with these settings. Nothing is sent until the first question.
    ///
    /// # Errors
    ///
    /// [`SetupError::PlainHttp`] when the settings send plain `http://` to another computer
    /// without allowing it.
    pub fn new(settings: ModelSettings) -> Result<AnthropicModel, SetupError> {
        Ok(AnthropicModel {
            exchange: Exchange::new(settings)?,
            effort: None,
        })
    }

    /// The effort level sent in `output_config.effort` (such as `low` or `medium`); `None`
    /// leaves the model's default.
    #[must_use]
    pub fn with_effort(self, effort: Option<&str>) -> AnthropicModel {
        AnthropicModel {
            effort: effort.map(str::to_owned),
            ..self
        }
    }

    /// The request body for a question.
    fn body(&self, question: &ModelQuestion) -> Json {
        let settings = &self.exchange.settings;
        let mut output = Map::new();
        let format = json!({ "type": "json_schema", "schema": question.schema() });
        let _previous = output.insert("format".to_owned(), format);
        if let Some(effort) = &self.effort {
            let _previous = output.insert("effort".to_owned(), Json::String(effort.clone()));
        }
        json!({
            "model": settings.model,
            "max_tokens": settings.max_tokens.unwrap_or(ANTHROPIC_MAX_TOKENS_DEFAULT),
            "system": question.system(),
            "messages": [{ "role": "user", "content": question.user() }],
            "output_config": output,
        })
    }
}

impl Model for AnthropicModel {
    fn ask(&mut self, question: &ModelQuestion, deadline: Instant) -> Result<String, AiFailure> {
        let mut headers = vec![("anthropic-version", ANTHROPIC_VERSION.to_owned())];
        if let Some(key) = &self.exchange.settings.key {
            headers.push(("x-api-key", key.reveal().to_owned()));
        }
        let answer = self
            .exchange
            .post(&self.body(question), &headers, deadline)?;
        text_of(&answer)
    }
}

impl fmt::Debug for AnthropicModel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AnthropicModel")
            .field("settings", &self.exchange.settings)
            .field("effort", &self.effort)
            .finish_non_exhaustive()
    }
}

/// The answer text of a Messages response: its last text block, when it ended by itself.
fn text_of(answer: &Json) -> Result<String, AiFailure> {
    match answer.get("stop_reason").and_then(Json::as_str) {
        Some("end_turn") => {}
        Some("refusal") => return Err(AiFailure::Refused),
        Some(_) | None => return Err(AiFailure::Broken),
    }
    let blocks = answer
        .get("content")
        .and_then(Json::as_array)
        .ok_or(AiFailure::Broken)?;
    blocks
        .iter()
        .rev()
        .find(|block| block.get("type").and_then(Json::as_str) == Some("text"))
        .and_then(|block| block.get("text"))
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or(AiFailure::Broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_finished_answer_is_read() {
        let finished = json!({
            "stop_reason": "end_turn",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{}"}]
        });
        assert_eq!(text_of(&finished).as_deref(), Ok("{}"));
        let refused = json!({"stop_reason": "refusal", "content": []});
        assert_eq!(text_of(&refused), Err(AiFailure::Refused));
        for reason in ["max_tokens", "schema_enforcement_failed"] {
            let cut = json!({"stop_reason": reason, "content": [{"type": "text", "text": "{"}]});
            assert_eq!(text_of(&cut), Err(AiFailure::Broken));
        }
        let empty = json!({"stop_reason": "end_turn", "content": []});
        assert_eq!(text_of(&empty), Err(AiFailure::Broken));
    }
}
