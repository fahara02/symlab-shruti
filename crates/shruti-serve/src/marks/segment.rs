//! What a `cut` or a `discard` says of the break just before its part: the part is the first of
//! a new capture segment, and `segment` says why the one before ended.
//!
//! ```json
//! { "kind": "cut", "part": 5, "partStart": 96000, "length": 24000,
//!   "segment": { "after": "gap", "why": "dropped", "samples": 128 } }
//! ```
//!
//! `after` is `deviceChange` (another microphone, or a new sample rate: `sampleRate`), `micLost`
//! (the microphone went away: `why`, such as `muted` or `interrupted`) or `gap` (`samples` never
//! reached the capture: `why`, `dropped` or `drift`). A client that loses samples in a gap leaves
//! a part number unsent for them and starts this part after them, so the engine reports them as
//! a `missing` part with their range; the `segment` here says why. Optional, so a bare cut or
//! discard still works. The hub takes it off before the engine reads the command and adds it to
//! the part's phrase, `notHeard` or `discarded` event.

use serde_json::{Map, Value, json};

use super::MarkProblem;

/// The most characters of a segment's `why`.
pub const WHY_CHARS_MAX: usize = 32;
/// The highest sample rate a segment may name, in Hz.
pub const SAMPLE_RATE_MAX: u64 = 768_000;

/// Why the segment before a part ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentAfter {
    /// Another input device, or a new sample rate.
    DeviceChange,
    /// The microphone went away (muted, ended, lost, or the system took the audio).
    MicLost,
    /// Samples never reached the capture.
    Gap,
}

impl SegmentAfter {
    /// Its name on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            SegmentAfter::DeviceChange => "deviceChange",
            SegmentAfter::MicLost => "micLost",
            SegmentAfter::Gap => "gap",
        }
    }

    /// The kind of this name, if it is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<SegmentAfter> {
        match name {
            "deviceChange" => Some(SegmentAfter::DeviceChange),
            "micLost" => Some(SegmentAfter::MicLost),
            "gap" => Some(SegmentAfter::Gap),
            _ => None,
        }
    }
}

/// The break before a part, as its cut or discard said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Why the segment before ended.
    pub after: SegmentAfter,
    /// The capture's reason, when it gave one: 1 to 32 ASCII letters.
    pub why: Option<String>,
    /// For a gap, the samples that never reached the capture.
    pub samples: Option<u64>,
    /// For a device change, the new device's rate in Hz (0 when the browser did not say).
    pub sample_rate: Option<u64>,
}

impl Segment {
    /// Its JSON, with only the keys it has.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        let _old = out.insert("after".to_owned(), json!(self.after.as_str()));
        if let Some(why) = &self.why {
            let _old = out.insert("why".to_owned(), json!(why));
        }
        if let Some(samples) = self.samples {
            let _old = out.insert("samples".to_owned(), json!(samples));
        }
        if let Some(rate) = self.sample_rate {
            let _old = out.insert("sampleRate".to_owned(), json!(rate));
        }
        Value::Object(out)
    }
}

/// Takes `segment` out of a cut's or a discard's JSON, if it has one.
///
/// # Errors
///
/// A `segment` that is not an object of `after` and, optionally, `why`, `samples` and
/// `sampleRate`; an `after` other than `deviceChange`, `micLost` or `gap`; a `why` that is not 1
/// to 32 ASCII letters; `samples` that are not a whole number above 0; a `sampleRate` that is
/// not a whole number up to 768000.
pub fn take(command: &mut Map<String, Value>) -> Result<Option<Segment>, MarkProblem> {
    let object = match command.remove("segment") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(object)) => object,
        Some(_) => return Err(("segment", "expected { after, why?, samples?, sampleRate? }")),
    };
    let known = ["after", "why", "samples", "sampleRate"];
    if object.keys().any(|key| !known.contains(&key.as_str())) {
        return Err((
            "segment",
            "expected only after, why, samples and sampleRate",
        ));
    }
    let after = object
        .get("after")
        .and_then(Value::as_str)
        .and_then(SegmentAfter::parse)
        .ok_or((
            "segment.after",
            "expected one of deviceChange, micLost, gap",
        ))?;
    Ok(Some(Segment {
        after,
        why: why_of(object.get("why"))?,
        samples: samples_of(object.get("samples"))?,
        sample_rate: rate_of(object.get("sampleRate"))?,
    }))
}

/// A segment's `why`, if it has one.
fn why_of(value: Option<&Value>) -> Result<Option<String>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if letters(text) => Ok(Some(text.clone())),
        Some(_) => Err(("segment.why", "expected 1 to 32 letters")),
    }
}

/// A segment's `samples`, if it has them.
fn samples_of(value: Option<&Value>) -> Result<Option<u64>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|samples| *samples > 0)
            .map(Some)
            .ok_or(("segment.samples", "expected a whole number above 0")),
    }
}

/// A segment's `sampleRate`, if it has one.
fn rate_of(value: Option<&Value>) -> Result<Option<u64>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|rate| *rate <= SAMPLE_RATE_MAX)
            .map(Some)
            .ok_or(("segment.sampleRate", "expected a whole number up to 768000")),
    }
}

/// A why: 1 to 32 ASCII letters.
fn letters(text: &str) -> bool {
    !text.is_empty() && text.len() <= WHY_CHARS_MAX && text.bytes().all(|b| b.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::marks::{Marks, PartMark};

    fn taken(command: &Value) -> Result<Option<PartMark>, MarkProblem> {
        let mut command = command.clone();
        let object = command.as_object_mut().unwrap();
        let taken = crate::marks::take(object);
        if taken.is_ok() {
            assert!(
                !object.contains_key("segment"),
                "the engine never sees segment"
            );
        }
        taken
    }

    // covers: REQ-ISON-004
    #[test]
    fn a_segment_comes_off_a_cut_and_a_discard() {
        let cut = json!({ "kind": "cut", "part": 5, "partStart": 96_000, "length": 24_000,
            "segment": { "after": "gap", "why": "dropped", "samples": 128 } });
        let gap = Segment {
            after: SegmentAfter::Gap,
            why: Some("dropped".to_owned()),
            samples: Some(128),
            sample_rate: None,
        };
        assert_eq!(taken(&cut).unwrap().unwrap().segment, Some(gap));
        let discard = json!({ "kind": "discard", "part": 2, "partStart": 0, "length": 9,
            "why": "short", "segment": { "after": "deviceChange", "sampleRate": 44_100 } });
        let mark = taken(&discard).unwrap().unwrap();
        assert_eq!(mark.segment.unwrap().sample_rate, Some(44_100));
        let bare = json!({ "kind": "discard", "part": 2, "segment": { "after": "micLost" } });
        let mark = taken(&bare).unwrap().unwrap();
        assert_eq!(mark.segment.map(|s| s.after), Some(SegmentAfter::MicLost));
    }

    // covers: REQ-ISON-004
    #[test]
    fn a_bad_segment_is_refused_by_name_on_a_cut_and_a_discard() {
        let refused = [
            (json!("gap"), "segment"),
            (json!({ "after": "gap", "x": 1 }), "segment"),
            (json!({ "why": "muted" }), "segment.after"),
            (json!({ "after": "pause" }), "segment.after"),
            (
                json!({ "after": "micLost", "why": "two words" }),
                "segment.why",
            ),
            (
                json!({ "after": "micLost", "why": "x".repeat(33) }),
                "segment.why",
            ),
            (json!({ "after": "gap", "samples": 0 }), "segment.samples"),
            (json!({ "after": "gap", "samples": 1.5 }), "segment.samples"),
            (
                json!({ "after": "deviceChange", "sampleRate": 768_001 }),
                "segment.sampleRate",
            ),
        ];
        for (segment, path) in refused {
            for kind in ["cut", "discard"] {
                let command = json!({ "kind": kind, "part": 1, "segment": segment });
                assert_eq!(
                    taken(&command).err().map(|(at, _)| at),
                    Some(path),
                    "{segment}"
                );
            }
        }
    }

    // covers: REQ-ISON-004
    #[test]
    fn a_segment_comes_back_on_the_phrase_the_not_heard_and_the_discarded_event() {
        let marks = Marks::default();
        let lost = json!({ "after": "micLost", "why": "interrupted" });
        let cut = json!({ "kind": "cut", "part": 1, "partStart": 0, "length": 9, "segment": lost });
        marks.keep("d", taken(&cut).unwrap().unwrap());
        let mark = marks.of("d", 1).unwrap();
        let mut phrase = json!({ "event": { "kind": "phrase", "phrase": { "part": 1 } } });
        crate::marks::add(&mut phrase, &mark);
        assert_eq!(phrase.pointer("/event/phrase/segment"), Some(&lost));
        let mut not_heard = json!({ "event": { "kind": "notHeard",
            "notHeard": { "part": 1, "reason": "unvoiced" } } });
        crate::marks::add(&mut not_heard, &mark);
        assert_eq!(not_heard.pointer("/event/notHeard/segment"), Some(&lost));
        let rate = json!({ "after": "deviceChange", "sampleRate": 8_000 });
        let discard = json!({ "kind": "discard", "part": 2, "partStart": 9, "length": 3,
            "why": "silent", "segment": rate });
        marks.keep("d", taken(&discard).unwrap().unwrap());
        let mut bare = json!({ "seq": 4, "kind": "discarded", "part": 2 });
        crate::marks::add_to_event(&mut bare, &marks.of("d", 2).unwrap());
        assert_eq!(bare["segment"], rate);
        assert_eq!(bare["why"], "silent");
    }
}
