//! Reading OpenRouter's answer: the JSON as text, or the failure an `error` object in it
//! stands for. Nothing of the answer is logged.

use serde_json::Value;
use shruti_hear::HearFailure;

/// The JSON of an answer, or the failure an `error` object in it stands for: OpenRouter sends
/// `200` as soon as a model takes a request and reports a later failure in the body.
fn answer_of(body: &[u8]) -> Result<Value, HearFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| HearFailure::Broken)?;
    match value.get("error") {
        None | Some(Value::Null) => Ok(value),
        Some(error) => Err(error
            .get("code")
            .and_then(Value::as_u64)
            .and_then(|code| u16::try_from(code).ok())
            .map_or(HearFailure::Broken, |code| {
                HearFailure::of_http_status(code, None)
            })),
    }
}

/// The text of a chat answer: `choices[0].message.content`, a string or text parts, with
/// surrounding whitespace and one pair of surrounding quotation marks taken off.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON, has no content, or the content is
/// empty; the failure its `error` stands for when it has one.
pub(crate) fn chat_text(body: &[u8]) -> Result<String, HearFailure> {
    let value = answer_of(body)?;
    let content = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .ok_or(HearFailure::Broken)?;
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => text_parts(parts).ok_or(HearFailure::Broken)?,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => {
            return Err(HearFailure::Broken);
        }
    };
    let text = unquote(&text);
    if text.is_empty() {
        return Err(HearFailure::Broken);
    }
    Ok(text.to_owned())
}

/// The text of every `text` part, in order; `None` when a part has none.
fn text_parts(parts: &[Value]) -> Option<String> {
    parts
        .iter()
        .map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Option<Vec<&str>>>()
        .map(|texts| texts.concat())
}

/// The text of a transcription answer, trimmed. It may be empty: nothing was said.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON or has no `text`; the failure its
/// `error` stands for when it has one.
pub(crate) fn transcription_text(body: &[u8]) -> Result<String, HearFailure> {
    let value = answer_of(body)?;
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or(HearFailure::Broken)?;
    Ok(text.trim().to_owned())
}

/// Pairs of quotation marks a model may wrap a transcript in.
const QUOTES: [(char, char); 4] = [
    ('"', '"'),
    ('\'', '\''),
    ('\u{201c}', '\u{201d}'),
    ('`', '`'),
];

/// The text without surrounding whitespace and one pair of surrounding quotation marks, when
/// the marks occur nowhere inside (`"a" or "b"` keeps its marks); no word is changed.
fn unquote(text: &str) -> &str {
    let trimmed = text.trim();
    QUOTES
        .iter()
        .find_map(|(open, close)| {
            trimmed
                .strip_prefix(*open)
                .and_then(|rest| rest.strip_suffix(*close))
                .filter(|inner| !inner.contains([*open, *close]))
        })
        .map_or(trimmed, str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_answers_lose_only_their_quotes() {
        let answer = |content: &str| {
            let body = serde_json::json!({"choices":[{"message":{"content":content}}]});
            chat_text(body.to_string().as_bytes())
        };
        assert_eq!(
            answer("  \"Open the valve.\"\n").unwrap(),
            "Open the valve."
        );
        assert_eq!(answer("\u{201c}it's\u{201d}").unwrap(), "it's");
        assert_eq!(answer("it's fine'").unwrap(), "it's fine'");
        assert_eq!(answer("\"a\" or \"b\"").unwrap(), "\"a\" or \"b\"");
        assert_eq!(answer(" \"\" "), Err(HearFailure::Broken));
    }

    #[test]
    fn chat_answers_of_parts_and_errors() {
        let parts = br#"{"choices":[{"message":{"content":[{"type":"text","text":"a b"}]}}]}"#;
        assert_eq!(chat_text(parts).unwrap(), "a b");
        let error = br#"{"error":{"code":502,"message":"down"}}"#;
        assert_eq!(chat_text(error), Err(HearFailure::Unavailable));
        assert_eq!(chat_text(b"{}"), Err(HearFailure::Broken));
    }

    #[test]
    fn transcription_answers_may_be_empty() {
        assert_eq!(transcription_text(br#"{"text":" a b "}"#).unwrap(), "a b");
        assert_eq!(transcription_text(br#"{"text":""}"#).unwrap(), "");
        assert_eq!(transcription_text(b"<html>"), Err(HearFailure::Broken));
    }
}
