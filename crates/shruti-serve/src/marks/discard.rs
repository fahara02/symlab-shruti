//! What a `discard` says about its part: `partStart`, its first sample on the dictation's clock,
//! `length`, its samples, and `why` the client dropped it (`silent`: the cutter judged it silent
//! under the cut policy `voicedRule: "share"`; `short`: a tail too short to hold words). Each is
//! optional, so a client that sends a bare `{ kind: "discard", part }` still works. The hub takes
//! them off before the engine reads the command, and adds them to the part's `discarded` event,
//! so the host can tell where every sample of a dictation went.

use serde_json::{Map, Value};

use super::{MarkProblem, PartMark};

/// Why a client discarded a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardWhy {
    /// The cutter judged it silent (cut policy `voicedRule: "share"`).
    Silent,
    /// A tail too short to hold words.
    Short,
}

impl DiscardWhy {
    /// Its name on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DiscardWhy::Silent => "silent",
            DiscardWhy::Short => "short",
        }
    }

    /// The why of this name, if it is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<DiscardWhy> {
        match name {
            "silent" => Some(DiscardWhy::Silent),
            "short" => Some(DiscardWhy::Short),
            _ => None,
        }
    }
}

/// Takes `partStart`, `length` and `why` out of a `discard` command's JSON. `Ok(None)`: it says
/// none of them (or has no part number the engine would take).
///
/// # Errors
///
/// A `partStart` or `length` that is not a whole number, a `length` of 0, a range past
/// 18446744073709551615, or a `why` other than `silent` or `short`.
pub fn take(command: &mut Map<String, Value>) -> Result<Option<PartMark>, MarkProblem> {
    let part_start = whole_of(command.remove("partStart"), "partStart")?;
    let length = whole_of(command.remove("length"), "length")?;
    let why = why_of(command.remove("why"))?;
    let segment = super::segment::take(command)?;
    if length == Some(0) {
        return Err(("length", "expected a whole number above 0"));
    }
    if let (Some(start), Some(samples)) = (part_start, length)
        && start.checked_add(samples).is_none()
    {
        return Err((
            "length",
            "expected partStart + length at most 18446744073709551615",
        ));
    }
    if part_start.is_none() && length.is_none() && why.is_none() && segment.is_none() {
        return Ok(None);
    }
    let part = command
        .get("part")
        .and_then(Value::as_u64)
        .and_then(|part| u32::try_from(part).ok());
    Ok(part.map(|part| PartMark {
        part,
        part_start,
        length,
        why,
        segment,
        ..PartMark::default()
    }))
}

/// A whole number of a discard, if it has one.
fn whole_of(value: Option<Value>, name: &'static str) -> Result<Option<u64>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or((name, "expected a whole number")),
    }
}

/// A discard's `why`, if it has one.
fn why_of(value: Option<Value>) -> Result<Option<DiscardWhy>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .and_then(DiscardWhy::parse)
            .map(Some)
            .ok_or(("why", "expected one of silent, short")),
    }
}

/// Adds a part's range, why and segment to its `discarded` event in JSON.
pub fn add(event: &mut Map<String, Value>, mark: &PartMark) {
    if let Some(start) = mark.part_start {
        let _old = event.insert("partStart".to_owned(), Value::from(start));
    }
    if let Some(length) = mark.length {
        let _old = event.insert("length".to_owned(), Value::from(length));
    }
    if let Some(why) = mark.why {
        let _old = event.insert("why".to_owned(), Value::from(why.as_str()));
    }
    if let Some(segment) = &mark.segment {
        let _old = event.insert("segment".to_owned(), segment.to_json());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::marks::Marks;

    fn taken(command: &Value) -> Result<Option<PartMark>, MarkProblem> {
        let mut command = command.clone();
        let object = command.as_object_mut().unwrap();
        let taken = crate::marks::take(object);
        if taken.is_ok() {
            for key in ["partStart", "length", "why"] {
                assert!(!object.contains_key(key), "the engine never sees {key}");
            }
        }
        taken
    }

    // covers: REQ-SERVE-056
    #[test]
    fn a_discards_range_and_why_come_off_and_bad_ones_are_named() {
        let silent = json!({ "kind": "discard", "part": 4, "partStart": 64_000,
            "length": 24_000, "why": "silent" });
        let expected = PartMark {
            part: 4,
            part_start: Some(64_000),
            length: Some(24_000),
            why: Some(DiscardWhy::Silent),
            ..PartMark::default()
        };
        assert_eq!(taken(&silent), Ok(Some(expected)));
        let short = json!({ "kind": "discard", "part": 5, "partStart": 0, "length": 1,
            "why": "short" });
        assert_eq!(taken(&short).unwrap().unwrap().why, Some(DiscardWhy::Short));
        assert_eq!(taken(&json!({ "kind": "discard", "part": 2 })), Ok(None));
        let refused = [
            (json!({ "why": "noise" }), "why"),
            (json!({ "why": 1 }), "why"),
            (json!({ "length": 0 }), "length"),
            (json!({ "length": -3 }), "length"),
            (json!({ "length": 1.5 }), "length"),
            (json!({ "partStart": "0" }), "partStart"),
            (json!({ "partStart": u64::MAX, "length": 1 }), "length"),
        ];
        for (extra, path) in refused {
            let mut command = json!({ "kind": "discard", "part": 1 });
            for (key, value) in extra.as_object().unwrap() {
                command[key] = value.clone();
            }
            assert_eq!(
                taken(&command).err().map(|(at, _)| at),
                Some(path),
                "{extra}"
            );
        }
    }

    // covers: REQ-SERVE-056
    #[test]
    fn a_discarded_event_carries_its_range_and_why() {
        let marks = Marks::default();
        let mark = taken(&json!({ "kind": "discard", "part": 3, "partStart": 48_000,
            "length": 8_000, "why": "short" }));
        marks.keep("d-1", mark.unwrap().unwrap());
        let mut message = json!({ "kind": "event",
            "event": { "seq": 9, "kind": "discarded", "part": 3 } });
        crate::marks::add(&mut message, &marks.of("d-1", 3).unwrap());
        let expected = json!({ "seq": 9, "kind": "discarded", "part": 3,
            "partStart": 48_000, "length": 8_000, "why": "short" });
        assert_eq!(message["event"], expected);
        let mut bare = json!({ "seq": 9, "kind": "discarded", "part": 3 });
        crate::marks::add_to_event(&mut bare, &marks.of("d-1", 3).unwrap());
        assert_eq!(bare, expected);
    }
}
