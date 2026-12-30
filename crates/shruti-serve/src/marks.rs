//! What the hub knows of a part besides its words, added to that part's phrase event for every
//! session and for the host's committer. From the client, on its `cut`: a host-defined `label`
//! (who spoke, say), `saidAtMs`, the wall time of the part's first sample as the client measured
//! it, and `rehomedFrom`, where a part moved by a re-home was first cut. From the hub itself:
//! `soundSha256`, the digest of the part's samples as heard ([`sound_sha256`]). The hub keeps
//! them per dictation and part, bounded. The engine's own commands and events do not change.
//! A `discard` may say the part's range and why it was dropped (`partStart`, `length`, `why`:
//! [`discard`]); they come back on its `discarded` event, so the host can account for every sample.
//! A cut or a discard may also say `segment`, why the capture segment before its part ended (a
//! device change, a microphone lost, a gap: [`segment`]); it comes back on the part's phrase,
//! `notHeard` or `discarded` event.
//! After a hub restart a client that keeps its sound sends its cuts again, and their marks come
//! back with them; a part heard before the restart is not heard again, so its phrase then has no
//! `soundSha256`.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value, json};
use shruti_core::{Event, EventKind};
use shruti_server::DictationId;

pub mod discard;
pub mod segment;

pub use discard::DiscardWhy;
pub use segment::{Segment, SegmentAfter};

/// The most characters of a label.
pub const LABEL_CHARS_MAX: usize = 32;
/// The most marks kept over every dictation; past it the oldest go.
const MARKS_MAX: usize = 100_000;

/// Where a part moved by a re-home was first cut: the dictation and its part there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RehomedFrom {
    /// The dictation the part was first cut in.
    pub dictation: String,
    /// Its part there.
    pub part: u32,
}

/// A part's marks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartMark {
    /// The part.
    pub part: u32,
    /// The host's label for it.
    pub label: Option<String>,
    /// When its first sample was said, in milliseconds since the epoch.
    pub said_at_ms: Option<u64>,
    /// Its first sample on the dictation's clock, as its cut or discard said.
    pub part_start: Option<u64>,
    /// Its samples, as its discard said.
    pub length: Option<u64>,
    /// Why the client discarded it, as its discard said.
    pub why: Option<DiscardWhy>,
    /// Where it was first cut, when a re-home moved it, as its cut said.
    pub rehomed_from: Option<RehomedFrom>,
    /// Why the capture segment before it ended, as its cut or discard said.
    pub segment: Option<Segment>,
    /// The digest of its samples as the hub heard them ([`sound_sha256`]).
    pub sound_sha256: Option<String>,
    /// For a Sankshep part, the digest of its packets as the client sent them
    /// (`compressedSha256`, `shruti_sankshep_sidecar::ogg::compressed_sha256`).
    pub compressed_sha256: Option<String>,
}

/// The lowercase hexadecimal SHA-256 of samples as 16-bit little-endian bytes, two per sample in
/// order, with no header: what a phrase's `soundSha256` and forwarded sound's
/// `Shruti-Sound-Sha256` say. The same samples give the same digest in any dictation.
#[must_use]
pub fn sound_sha256(samples: &[i16]) -> String {
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    for chunk in samples.chunks(4_096) {
        let bytes: Vec<u8> = chunk
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        context.update(&bytes);
    }
    hex(context.finish().as_ref())
}

/// Bytes as lowercase hexadecimal.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The marks kept, with the order they were kept in, so the oldest goes first.
#[derive(Debug, Default)]
struct Kept {
    /// Each part's order and marks.
    marks: BTreeMap<(String, u32), (u64, PartMark)>,
    /// The parts by order.
    by_order: BTreeMap<u64, (String, u32)>,
    /// The next order.
    next: u64,
}

impl Kept {
    /// Puts a part's marks, made from its old ones, as the newest; the oldest goes when full.
    fn put(&mut self, key: (String, u32), make: impl FnOnce(Option<PartMark>) -> PartMark) {
        let old = self.marks.remove(&key).map(|(order, mark)| {
            let _gone = self.by_order.remove(&order);
            mark
        });
        if self.marks.len() >= MARKS_MAX
            && let Some((_order, oldest)) = self.by_order.pop_first()
        {
            let _gone = self.marks.remove(&oldest);
        }
        let order = self.next;
        self.next = self.next.saturating_add(1);
        let _none = self.by_order.insert(order, key.clone());
        let _none = self.marks.insert(key, (order, make(old)));
    }
}

/// Whether a part's marks came from a cut (or a hearing): any of what a cut or the hub says.
fn was_cut(mark: &PartMark) -> bool {
    mark.label.is_some()
        || mark.said_at_ms.is_some()
        || mark.rehomed_from.is_some()
        || mark.sound_sha256.is_some()
        || mark.compressed_sha256.is_some()
}

/// The marks of every dictation.
#[derive(Debug, Default)]
pub struct Marks(Mutex<Kept>);

impl Marks {
    /// Keeps what a cut or a discard said about its part; a digest the hub already has stays.
    /// A discard never replaces what a cut said: a part that was cut (and perhaps heard) keeps
    /// its label, spoken time and origin, whatever a later discard of it claims.
    pub fn keep(&self, dictation: &str, mark: PartMark) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (dictation.to_owned(), mark.part);
        kept.put(key, |old| match old {
            Some(old) if mark.why.is_some() && old.why.is_none() && was_cut(&old) => old,
            _ => PartMark {
                sound_sha256: mark
                    .sound_sha256
                    .or_else(|| old.as_ref().and_then(|old| old.sound_sha256.clone())),
                compressed_sha256: mark
                    .compressed_sha256
                    .or_else(|| old.and_then(|old| old.compressed_sha256)),
                ..mark
            },
        });
    }

    /// Keeps the digest of a part's samples as heard ([`sound_sha256`]); its other marks stay.
    pub fn heard(&self, dictation: &str, part: u32, digest: String) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.put((dictation.to_owned(), part), |old| PartMark {
            part,
            sound_sha256: Some(digest),
            ..old.unwrap_or_default()
        });
    }

    /// Keeps the digest of a Sankshep part's packets (`compressedSha256`); its other marks stay.
    pub fn compressed(&self, dictation: &str, part: u32, digest: String) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.put((dictation.to_owned(), part), |old| PartMark {
            part,
            compressed_sha256: Some(digest),
            ..old.unwrap_or_default()
        });
    }

    /// A part's marks, if it has any.
    #[must_use]
    pub fn of(&self, dictation: &str, part: u32) -> Option<PartMark> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.marks
            .get(&(dictation.to_owned(), part))
            .map(|(_order, mark)| mark.clone())
    }

    /// The marks of the part an event is about, if it is a phrase, a not-heard part or a
    /// discard with marks.
    #[must_use]
    pub fn of_event(&self, dictation: &str, event: &Event) -> Option<PartMark> {
        if let EventKind::Phrase(phrase) = &event.kind {
            self.of(dictation, phrase.part.0)
        } else if let EventKind::NotHeard(not_heard) = &event.kind {
            self.of(dictation, not_heard.part.0)
        } else if let EventKind::Discarded { part } = &event.kind {
            self.of(dictation, part.0)
        } else {
            None
        }
    }
}

/// A problem with a mark: its path in the command and what was expected.
pub type MarkProblem = (&'static str, &'static str);

/// Takes `label`, `saidAtMs`, `rehomedFrom` and `segment` out of a `cut` command's JSON, and
/// `partStart`, `length`, `why` and `segment` out of a `discard`'s ([`discard::take`]), so the
/// engine's reader sees the command it knows. `Err`: a problem with them, its path and what was
/// expected.
///
/// # Errors
///
/// A label that is not 1 to 32 letters, digits, `-` or `_`, a `saidAtMs` that is not a whole
/// number, or a `rehomedFrom` that is not `{ dictationId, part }` with a dictation id (1 to 64
/// letters, digits, `-` or `_`) and a part number (0 to 4294967295); a bad discard range or why;
/// a bad `segment` ([`segment::take`]).
pub fn take(command: &mut Map<String, Value>) -> Result<Option<PartMark>, MarkProblem> {
    let kind = command.get("kind").and_then(Value::as_str);
    if kind == Some("discard") {
        return discard::take(command);
    }
    if kind != Some("cut") {
        return Ok(None);
    }
    let label = label_of(command.remove("label"))?;
    let said_at_ms = said_of(command.remove("saidAtMs"))?;
    let rehomed_from = rehomed_of(command.remove("rehomedFrom"))?;
    let segment = segment::take(command)?;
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
        rehomed_from,
        segment,
        ..PartMark::default()
    }))
}

/// A cut's `label`, if it has one.
fn label_of(value: Option<Value>) -> Result<Option<String>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if fits(&text) => Ok(Some(text)),
        Some(_) => Err(("label", "expected 1 to 32 letters, digits, - or _")),
    }
}

/// A cut's `saidAtMs`, if it has one.
fn said_of(value: Option<Value>) -> Result<Option<u64>, MarkProblem> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or(("saidAtMs", "expected a whole number")),
    }
}

/// A cut's `rehomedFrom`, if it has one: `{ dictationId, part }` and nothing else.
fn rehomed_of(value: Option<Value>) -> Result<Option<RehomedFrom>, MarkProblem> {
    let object = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(object)) => object,
        Some(_) => return Err(("rehomedFrom", "expected { dictationId, part }")),
    };
    if object
        .keys()
        .any(|key| key != "dictationId" && key != "part")
    {
        return Err(("rehomedFrom", "expected only dictationId and part"));
    }
    let dictation = object
        .get("dictationId")
        .and_then(Value::as_str)
        .and_then(DictationId::parse)
        .ok_or(("rehomedFrom.dictationId", "expected a dictation id"))?;
    let part = object
        .get("part")
        .and_then(Value::as_u64)
        .and_then(|part| u32::try_from(part).ok())
        .ok_or((
            "rehomedFrom.part",
            "expected a part number, 0 to 4294967295",
        ))?;
    Ok(Some(RehomedFrom {
        dictation: dictation.as_str().to_owned(),
        part,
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

/// Adds a part's marks to the event of a message in JSON (`{ event: {...} }`): to a phrase's
/// `phrase`, to a `discarded` event itself ([`discard::add`]), and a `segment` to a `notHeard`.
pub fn add(value: &mut Value, mark: &PartMark) {
    if let Some(event) = value.get_mut("event").and_then(Value::as_object_mut)
        && event.get("kind").and_then(Value::as_str) == Some("discarded")
    {
        discard::add(event, mark);
        return;
    }
    if let Some(not_heard) = value
        .pointer_mut("/event/notHeard")
        .and_then(Value::as_object_mut)
    {
        if let Some(segment) = &mark.segment {
            let _old = not_heard.insert("segment".to_owned(), segment.to_json());
        }
        return;
    }
    let phrase = value
        .pointer_mut("/event/phrase")
        .and_then(Value::as_object_mut);
    let Some(phrase) = phrase else {
        return;
    };
    if let Some(label) = &mark.label {
        let _old = phrase.insert("label".to_owned(), Value::from(label.as_str()));
    }
    if let Some(said) = mark.said_at_ms {
        let _old = phrase.insert("saidAtMs".to_owned(), Value::from(said));
    }
    if let Some(from) = &mark.rehomed_from {
        let from = json!({ "dictationId": from.dictation, "part": from.part });
        let _old = phrase.insert("rehomedFrom".to_owned(), from);
    }
    add_digests(phrase, mark);
    if let Some(segment) = &mark.segment {
        let _old = phrase.insert("segment".to_owned(), segment.to_json());
    }
}

/// Adds a part's digests to its phrase: `soundSha256`, and `compressedSha256` for a Sankshep part.
fn add_digests(phrase: &mut serde_json::Map<String, Value>, mark: &PartMark) {
    if let Some(digest) = &mark.sound_sha256 {
        let _old = phrase.insert("soundSha256".to_owned(), Value::from(digest.as_str()));
    }
    if let Some(digest) = &mark.compressed_sha256 {
        let _old = phrase.insert("compressedSha256".to_owned(), Value::from(digest.as_str()));
    }
}

/// Adds a part's marks to a bare event's JSON (`{ seq, kind: "phrase", phrase: {...} }`, or a
/// `discarded` event).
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

    // covers: REQ-SERVE-056
    #[test]
    fn a_later_discard_never_replaces_what_a_cut_said() {
        let marks = Marks::default();
        let origin = RehomedFrom {
            dictation: "first".to_owned(),
            part: 3,
        };
        marks.keep(
            "d",
            PartMark {
                part: 0,
                label: Some("intro".to_owned()),
                rehomed_from: Some(origin.clone()),
                ..PartMark::default()
            },
        );
        marks.keep(
            "d",
            PartMark {
                part: 0,
                length: Some(1_600),
                why: Some(DiscardWhy::Silent),
                ..PartMark::default()
            },
        );
        let kept = marks.of("d", 0).unwrap();
        assert_eq!(kept.rehomed_from, Some(origin));
        assert_eq!(kept.label.as_deref(), Some("intro"));
        assert_eq!(kept.why, None);
        // A part only ever discarded keeps its discard's marks.
        marks.keep(
            "d",
            PartMark {
                part: 1,
                length: Some(800),
                why: Some(DiscardWhy::Short),
                ..PartMark::default()
            },
        );
        assert_eq!(marks.of("d", 1).unwrap().why, Some(DiscardWhy::Short));
    }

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
                ..PartMark::default()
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

    // covers: REQ-SERVE-051
    #[test]
    fn rehomed_from_comes_off_a_cut_and_bad_ones_are_named() {
        let mut cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 9,
            "rehomedFrom": { "dictationId": "d-old_1", "part": 4 } });
        let object = cut.as_object_mut().unwrap();
        let from = RehomedFrom {
            dictation: "d-old_1".to_owned(),
            part: 4,
        };
        let mark = take(object).unwrap().unwrap();
        assert_eq!(mark.rehomed_from, Some(from));
        assert!(
            !object.contains_key("rehomedFrom"),
            "the engine never sees it"
        );
        let mut none = json!({ "kind": "cut", "part": 1, "rehomedFrom": null });
        let mark = take(none.as_object_mut().unwrap()).unwrap().unwrap();
        assert_eq!(mark.rehomed_from, None);
    }

    // covers: REQ-SERVE-051
    #[test]
    fn a_bad_rehomed_from_is_refused_by_name() {
        let refused = [
            (json!("d-old"), "rehomedFrom"),
            (
                json!({ "dictationId": "d", "part": 1, "x": 1 }),
                "rehomedFrom",
            ),
            (
                json!({ "dictationId": "two words", "part": 1 }),
                "rehomedFrom.dictationId",
            ),
            (
                json!({ "dictationId": "x".repeat(65), "part": 1 }),
                "rehomedFrom.dictationId",
            ),
            (json!({ "part": 1 }), "rehomedFrom.dictationId"),
            (
                json!({ "dictationId": "d", "part": -1 }),
                "rehomedFrom.part",
            ),
            (
                json!({ "dictationId": "d", "part": 4_294_967_296_u64 }),
                "rehomedFrom.part",
            ),
            (
                json!({ "dictationId": "d", "part": 1.5 }),
                "rehomedFrom.part",
            ),
        ];
        for (from, path) in refused {
            let mut bad = json!({ "kind": "cut", "part": 1, "rehomedFrom": from });
            let object = bad.as_object_mut().unwrap();
            assert_eq!(take(object).err().map(|(at, _)| at), Some(path), "{from}");
        }
    }

    // covers: REQ-SERVE-050
    #[test]
    fn the_sound_digest_is_of_the_samples_alone_as_16_bit_little_endian() {
        assert_eq!(
            sound_sha256(&[1, -1]),
            "16b8cb1fe734fbc60c6763c94c9e4cc55840ae966e7e508ba82f539d82702511"
        );
        assert_eq!(
            sound_sha256(&[]),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let long: Vec<i16> = (0..10_000_i32)
            .map(|i| i16::try_from(i * 37 % 2_000 - 1_000).unwrap())
            .collect();
        assert_eq!(
            sound_sha256(&long),
            "3bcda9901505298c5860fd446db91f39ce828ee146d5704f3eaa9cb5d3f7e0b9"
        );
    }

    // covers: REQ-SERVE-050, REQ-SERVE-051
    #[test]
    fn a_phrase_carries_its_parts_digest_and_origin_and_a_cut_again_keeps_the_digest() {
        let marks = Marks::default();
        let from = RehomedFrom {
            dictation: "d-old".to_owned(),
            part: 7,
        };
        let cut = PartMark {
            part: 2,
            rehomed_from: Some(from),
            ..PartMark::default()
        };
        marks.keep("d-new", cut.clone());
        marks.heard("d-new", 2, sound_sha256(&[1, -1]));
        marks.keep("d-new", cut);
        let mark = marks.of("d-new", 2).unwrap();
        let mut message = json!({ "event": { "kind": "phrase", "phrase": { "part": 2 } } });
        add(&mut message, &mark);
        assert_eq!(
            message.pointer("/event/phrase/rehomedFrom"),
            Some(&json!({ "dictationId": "d-old", "part": 7 }))
        );
        assert_eq!(
            message.pointer("/event/phrase/soundSha256"),
            Some(&json!(sound_sha256(&[1, -1])))
        );
        marks.heard("d-other", 0, sound_sha256(&[]));
        assert_eq!(marks.of("d-other", 0).unwrap().rehomed_from, None);
    }
}
