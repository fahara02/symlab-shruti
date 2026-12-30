//! W3C trace context (`traceparent`) for one dictation. The browser mints one per dictation and
//! sends it in its hello (`traceparent`) or, over HTTP, as the `traceparent` header of
//! `POST /v1/sessions`. The hub keeps it per dictation, bounded, and derives its own span from it
//! (the same trace, a parent id of its own), which it sends on as the `traceparent` header to the
//! HTTP recognisers, the host's vocabulary hook and sound sink, and in the committer's pull.
//!
//! A value that does not fit the W3C form is ignored, as the standard says: the dictation goes on
//! without a trace, never refused. Ids are derived by hashing, never drawn at random, so the same
//! trace gives the same hub span on every run.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;
use shruti_core::fnv1a;

/// The length of a version-00 `traceparent`: `00-<32 hex>-<16 hex>-<2 hex>`.
pub const TRACEPARENT_CHARS: usize = 55;
/// The most dictations whose trace is kept; past it the oldest go.
const TRACES_MAX: usize = 65_536;
/// What the hash of the hub's span begins with.
const SPAN_DOMAIN: &[u8] = b"shruti-nadi-span\0";
/// What the hash of a part's span begins with.
const PART_DOMAIN: &[u8] = b"shruti-nadi-part\0";

/// A checked `traceparent`: lowercase hexadecimal ids, none all zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceParent {
    /// The trace id: 32 hexadecimal digits.
    pub trace_id: String,
    /// The parent (span) id: 16 hexadecimal digits.
    pub parent_id: String,
    /// The trace flags (bit 0: sampled).
    pub flags: u8,
}

/// Something that gives the `traceparent` header of a dictation's next outgoing call, if any.
pub use shruti_hear::TraceSource;

impl TraceParent {
    /// Reads a `traceparent` header value; `None` when it does not fit the W3C form. A version
    /// above `00` is read by its first four fields, as the standard asks.
    #[must_use]
    pub fn parse(text: &str) -> Option<TraceParent> {
        let text = text.trim();
        let head = text.get(..TRACEPARENT_CHARS)?;
        let rest = text.get(TRACEPARENT_CHARS..)?;
        let mut fields = head.split('-');
        let version = fields.next()?;
        let (trace_id, parent_id, flags) = (fields.next()?, fields.next()?, fields.next()?);
        let version_ok = hex(version, 2) && version != "ff";
        let rest_ok = if version == "00" {
            rest.is_empty()
        } else {
            rest.is_empty() || rest.starts_with('-')
        };
        let ids_ok = hex(trace_id, 32) && hex(parent_id, 16) && hex(flags, 2);
        if !(version_ok && rest_ok && ids_ok) || zero(trace_id) || zero(parent_id) {
            return None;
        }
        Some(TraceParent {
            trace_id: trace_id.to_owned(),
            parent_id: parent_id.to_owned(),
            flags: u8::from_str_radix(flags, 16).ok()?,
        })
    }

    /// The header value, version `00`.
    #[must_use]
    pub fn header(&self) -> String {
        format!("00-{}-{}-{:02x}", self.trace_id, self.parent_id, self.flags)
    }

    /// The hub's span in this trace: the same trace id and flags, a parent id hashed from the
    /// browser's, so the same browser span always gives the same hub span.
    #[must_use]
    pub fn hub_span(&self) -> TraceParent {
        let mut bytes = SPAN_DOMAIN.to_vec();
        bytes.extend_from_slice(self.trace_id.as_bytes());
        bytes.extend_from_slice(self.parent_id.as_bytes());
        TraceParent {
            trace_id: self.trace_id.clone(),
            parent_id: span_id(&bytes),
            flags: self.flags,
        }
    }

    /// The span id of one part of the dictation, under this (hub) span.
    #[must_use]
    pub fn part_span_id(&self, part: u32) -> String {
        let mut bytes = PART_DOMAIN.to_vec();
        bytes.extend_from_slice(self.trace_id.as_bytes());
        bytes.extend_from_slice(self.parent_id.as_bytes());
        bytes.extend_from_slice(&part.to_le_bytes());
        span_id(&bytes)
    }
}

/// The `traceparent` a hello carries, when it is a JSON object with a value that fits.
#[must_use]
pub fn of_hello(text: &str) -> Option<TraceParent> {
    if !text.contains("traceparent") {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .get("traceparent")?
        .as_str()
        .and_then(TraceParent::parse)
}

/// The traces of the dictations, by id: the browser's span as it came.
#[derive(Debug, Default)]
pub struct Traces(Mutex<(HashMap<String, TraceParent>, VecDeque<String>)>);

impl Traces {
    /// Keeps a dictation's trace; a later one for the same dictation replaces it.
    pub fn keep(&self, dictation: &str, trace: TraceParent) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (map, order) = &mut *kept;
        if map.insert(dictation.to_owned(), trace).is_none() {
            order.push_back(dictation.to_owned());
        }
        while map.len() > TRACES_MAX {
            let Some(oldest) = order.pop_front() else {
                break;
            };
            let _gone = map.remove(&oldest);
        }
    }

    /// The hub's span of a dictation, when its trace is known.
    #[must_use]
    pub fn hub_span(&self, dictation: &str) -> Option<TraceParent> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.0.get(dictation).map(TraceParent::hub_span)
    }
}

/// Lowercase hexadecimal of exactly `length` digits.
fn hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// All zeros.
fn zero(text: &str) -> bool {
    text.bytes().all(|byte| byte == b'0')
}

/// A span id of 16 hexadecimal digits from a hash; never all zero.
fn span_id(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a(bytes).max(1))
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    const GOOD: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

    // covers: REQ-NADI-001
    #[test]
    fn a_traceparent_is_read_as_the_standard_says_and_a_bad_one_is_ignored() {
        let trace = TraceParent::parse(GOOD).unwrap();
        assert_eq!(trace.header(), GOOD);
        assert_eq!(trace.flags, 1);
        for bad in [
            "",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7",
            "00-4BF92F3577B34DA6A3CE929D0E0E4736-00f067aa0ba902b7-01",
            "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-0000000000000000-01",
            "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01-extra",
            "00_4bf92f3577b34da6a3ce929d0e0e4736_00f067aa0ba902b7_01",
        ] {
            assert_eq!(TraceParent::parse(bad), None, "{bad}");
        }
        let later = format!("01{}-what-comes-later", &GOOD[2..]);
        assert!(TraceParent::parse(&later).is_some(), "a later version");
    }

    // covers: REQ-NADI-001
    #[test]
    fn the_hub_span_is_the_same_trace_with_a_derived_parent_and_stays_the_same() {
        let trace = TraceParent::parse(GOOD).unwrap();
        let hub = trace.hub_span();
        assert_eq!(hub.trace_id, trace.trace_id);
        assert_ne!(hub.parent_id, trace.parent_id);
        assert_eq!(hub, trace.hub_span(), "derived, not drawn");
        assert_ne!(hub.part_span_id(0), hub.part_span_id(1));
        let traces = Traces::default();
        traces.keep("d-1", trace);
        assert_eq!(traces.hub_span("d-1"), Some(hub));
        assert_eq!(traces.hub_span("d-2"), None);
        let hello =
            format!(r#"{{"kind":"open","profile":"p","role":"speaker","traceparent":"{GOOD}"}}"#);
        assert!(of_hello(&hello).is_some());
        assert!(of_hello(r#"{"kind":"open","traceparent":"nonsense"}"#).is_none());
    }

    // covers: REQ-NADI-001
    #[test]
    fn traces_are_bounded() {
        let traces = Traces::default();
        let trace = TraceParent::parse(GOOD).unwrap();
        for number in 0..=TRACES_MAX {
            traces.keep(&format!("d-{number}"), trace.clone());
        }
        assert_eq!(traces.hub_span("d-0"), None, "the oldest went");
        assert!(traces.hub_span(&format!("d-{TRACES_MAX}")).is_some());
    }
}
