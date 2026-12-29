//! What a client says about a part besides its sound, on its `cut`: a host-defined `label` (who
//! spoke, say) and `saidAtMs`, the wall time of the part's first sample as the client measured it.
//! The hub keeps them per dictation and part, bounded, and adds them to that part's phrase event
//! for every session and for the host's committer. The engine's own commands and events do not
//! change. After a hub restart a client that keeps its sound sends its cuts again, and their marks
//! come back with them.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value};
use shruti_core::{Event, EventKind};

/// The most characters of a label.
pub const LABEL_CHARS_MAX: usize = 32;
/// The most marks kept over every dictation; past it the oldest go.
const MARKS_MAX: usize = 100_000;

/// A part's marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartMark {
    /// The part.
    pub part: u32,
    /// The host's label for it.
    pub label: Option<String>,
    /// When its first sample was said, in milliseconds since the epoch.
    pub said_at_ms: Option<u64>,
    /// Its first sample on the dictation's clock, as its cut said (for forwarded sound).
    pub part_start: Option<u64>,
}

/// The marks of every dictation.
#[derive(Debug, Default)]
pub struct Marks(Mutex<BTreeMap<(String, u32), (u64, PartMark)>>);

impl Marks {
    /// Keeps a part's marks.
    pub fn keep(&self, dictation: &str, mark: PartMark) {
        let mut marks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let order = marks
            .values()
            .map(|(order, _)| *order)
            .max()
            .map_or(0, |last| last.saturating_add(1));
        if marks.len() >= MARKS_MAX {
            let oldest = marks
                .iter()
                .min_by_key(|(_key, (order, _))| *order)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                let _gone = marks.remove(&oldest);
            }
        }
        let _old = marks.insert((dictation.to_owned(), mark.part), (order, mark));
    }

    /// A part's marks, if it has any.
    #[must_use]
    pub fn of(&self, dictation: &str, part: u32) -> Option<PartMark> {
        let marks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        marks
            .get(&(dictation.to_owned(), part))
            .map(|(_order, mark)| mark.clone())
    }

    /// The marks of the phrase an event carries, if it is a phrase with marks.
    #[must_use]
    pub fn of_event(&self, dictation: &str, event: &Event) -> Option<PartMark> {
        if let EventKind::Phrase(phrase) = &event.kind {
            self.of(dictation, phrase.part.0)
        } else {
            None
        }
    }
}

/// Takes `label` and `saidAtMs` out of a `cut` command's JSON, so the engine's reader sees the
/// command it knows. `Err`: a problem with them, its path and what was expected.
///
/// # Errors
///
/// A label that is not 1 to 32 letters, digits, `-` or `_`, or a `saidAtMs` that is not a whole
/// number.
pub fn take(
    command: &mut Map<String, Value>,
) -> Result<Option<PartMark>, (&'static str, &'static str)> {
    if command.get("kind").and_then(Value::as_str) != Some("cut") {
        return Ok(None);
    }
    let label = command.remove("label");
    let said = command.remove("saidAtMs");
    let label = match label {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if fits(&text) => Some(text),
        Some(_) => return Err(("label", "expected 1 to 32 letters, digits, - or _")),
    };
    let said_at_ms = match said {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .ok_or(("saidAtMs", "expected a whole number"))?,
        ),
    };
    let part = command
        .get("part")
        .and_then(Value::as_u64)
        .and_then(|part| u32::try_from(part).ok());
    let part_start = command.get("partStart").and_then(Value::as_u64);
    Ok(part.map(|part| PartMark {
        part,
        label,
        said_at_ms,
        part_start,
    }))
}

/// A label: 1 to 32 ASCII letters, digits, `-` or `_`.
fn fits(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= LABEL_CHARS_MAX
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Adds a part's marks to a phrase in JSON (`{ phrase: {...} }` or a message holding one).
pub fn add(value: &mut Value, mark: &PartMark) {
    let phrase = value
        .pointer_mut("/event/phrase")
        .and_then(Value::as_object_mut);
    if let Some(phrase) = phrase {
        if let Some(label) = &mark.label {
            let _old = phrase.insert("label".to_owned(), Value::from(label.as_str()));
        }
        if let Some(said) = mark.said_at_ms {
            let _old = phrase.insert("saidAtMs".to_owned(), Value::from(said));
        }
    }
}

/// Adds a part's marks to a bare event's JSON (`{ seq, kind: "phrase", phrase: {...} }`).
pub fn add_to_event(value: &mut Value, mark: &PartMark) {
    let mut wrapped = Value::Object(Map::from_iter([("event".to_owned(), value.take())]));
    add(&mut wrapped, mark);
    if let Some(event) = wrapped.get_mut("event") {
        *value = event.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn marks_come_off_a_cut_and_bad_ones_are_named() {
        let mut cut = json!({ "kind": "cut", "part": 3, "partStart": 0, "length": 9,
            "label": "guest-1", "saidAtMs": 1_798_000 });
        if let Some(object) = cut.as_object_mut() {
            let expected = PartMark {
                part: 3,
                label: Some("guest-1".to_owned()),
                said_at_ms: Some(1_798_000),
                part_start: Some(0),
            };
            assert_eq!(take(object), Ok(Some(expected)));
            assert!(!object.contains_key("label") && !object.contains_key("saidAtMs"));
        }
        let mut bad = json!({ "kind": "cut", "part": 1, "label": "two words" });
        if let Some(object) = bad.as_object_mut() {
            assert_eq!(take(object).err().map(|(path, _)| path), Some("label"));
        }
        let mut other = json!({ "kind": "pause", "label": "x" });
        if let Some(object) = other.as_object_mut() {
            assert_eq!(take(object), Ok(None));
        }
    }
}
