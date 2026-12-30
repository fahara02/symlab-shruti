//! Events as JSON: `{ seq, at, kind, … }`. An event whose kind carries one of the core's structs
//! holds it under a key of its own (`phrase`, `notHeard`, `missing`, `focus`, `placement`,
//! `question`, `settings`), so that no key of the struct can collide with `kind`.

use serde_json::{Value, json};
use shruti_core::{
    Change, Doubt, Event, EventKind, Gap, Item, ItemId, Missing, NotCarriedOut, NotHeard,
    NotHeardReason, Owner, Phrase, Placement, Question, QuestionKind, Stretch, UnmadeChange,
    VoiceCommand,
};

use crate::settings::{field_json, settings_json};
use crate::shapes::{
    certainty_json, confidence_json, focus_json, form_json, place_json, reply_json, span_json,
    spans_json, word_range_json,
};
use crate::step::placement_fault_json;

/// An event.
#[must_use]
pub fn event_json(event: &Event) -> Value {
    let mut value = kind_json(&event.kind);
    if let Value::Object(map) = &mut value {
        let _none = map.insert("seq".to_owned(), Value::from(event.seq.0));
        let _none = map.insert("at".to_owned(), Value::from(event.at.0));
    }
    value
}

/// The kind of an event with what it carries.
fn kind_json(kind: &EventKind) -> Value {
    match kind {
        EventKind::Started(settings) => with("started", "settings", settings_json(settings)),
        EventKind::Rebuilt { epoch } => with("rebuilt", "epoch", Value::from(epoch.0)),
        EventKind::Phrase(phrase) => with("phrase", "phrase", phrase_json(phrase)),
        EventKind::NotHeard(not_heard) => with("notHeard", "notHeard", not_heard_json(not_heard)),
        EventKind::Discarded { part } => with("discarded", "part", Value::from(part.0)),
        EventKind::Missing(missing) => with("missing", "missing", missing_json(missing)),
        EventKind::LanguageSet { from, code } => {
            json!({ "kind": "languageSet", "from": from.0, "code": code })
        }
        EventKind::FocusSet(focus) => with("focusSet", "focus", focus_json(focus)),
        EventKind::Paused => json!({ "kind": "paused" }),
        EventKind::Unpaused => json!({ "kind": "unpaused" }),
        EventKind::Undone { part, kept } => {
            json!({ "kind": "undone", "part": part.0, "kept": item_ids(kept) })
        }
        EventKind::Edited { items } => with("edited", "items", item_ids(items)),
        EventKind::Placed(placement) => with("placed", "placement", placement_json(placement)),
        EventKind::Asked(question) => with("asked", "question", question_json(question)),
        EventKind::Answered { question, reply } => {
            json!({ "kind": "answered", "question": question.0, "reply": reply_json(reply) })
        }
        EventKind::Stopping { next_part } => with("stopping", "nextPart", next_part.0.into()),
        EventKind::LeftNotPlaced { why } => {
            with("leftNotPlaced", "why", placement_fault_json(*why))
        }
        EventKind::Spoken { part, command } => {
            json!({ "kind": "spoken", "part": part.0, "command": voice_command_json(*command) })
        }
        EventKind::Corrected { target, with } => json!({
            "kind": "corrected", "target": span_json(target), "with": span_json(with),
        }),
        EventKind::NotCarriedOut(change) => with("notCarriedOut", "change", unmade_json(change)),
        EventKind::LateText { part, text } => late_text_json(*part, text),
        EventKind::Finished { phrases, revision } => {
            json!({ "kind": "finished", "phrases": phrases, "revision": revision.0 })
        }
        EventKind::PlaceAsked => json!({ "kind": "placeAsked" }),
        EventKind::FieldAdded(field) => with("fieldAdded", "field", field_json(field)),
    }
}

/// `{ kind: "lateText", part, text }`.
fn late_text_json(part: shruti_core::PartNo, text: &shruti_core::Spoken) -> Value {
    json!({ "kind": "lateText", "part": part.0, "text": text.as_str() })
}

/// `{ part, command, reason, waitsFor }`: a spoken change not carried out; `waitsFor` is the part
/// not heard it waits on, or `null`.
#[must_use]
pub fn unmade_json(change: &UnmadeChange) -> Value {
    json!({
        "part": change.part.0,
        "command": voice_command_json(change.command),
        "reason": not_carried_out_json(&change.reason),
        "waitsFor": change.reason.waits_for().map(|part| part.0),
    })
}

/// `{ kind, … }`: `targetUnknown` with `missingPart`, `noTarget`, `severalTargets`,
/// `alreadyThatValue`, `hiddenInLongerWord` with `word`, `belongsToPerson` with `item` (or
/// `null` for typed text), `waitsOnQuestion` with `question`.
#[must_use]
pub fn not_carried_out_json(reason: &NotCarriedOut) -> Value {
    match reason {
        NotCarriedOut::TargetUnknown { missing_part } => {
            json!({ "kind": "targetUnknown", "missingPart": missing_part.0 })
        }
        NotCarriedOut::NoTarget => json!({ "kind": "noTarget" }),
        NotCarriedOut::SeveralTargets => json!({ "kind": "severalTargets" }),
        NotCarriedOut::AlreadyThatValue => json!({ "kind": "alreadyThatValue" }),
        NotCarriedOut::HiddenInLongerWord { word } => {
            json!({ "kind": "hiddenInLongerWord", "word": word.as_str() })
        }
        NotCarriedOut::BelongsToPerson { item } => {
            json!({ "kind": "belongsToPerson", "item": item.map(|item| item.0) })
        }
        NotCarriedOut::WaitsOnQuestion { question } => {
            json!({ "kind": "waitsOnQuestion", "question": question.0 })
        }
    }
}

/// `"undoLast"`, `"correctLast"`, `"change"`, `"nextRow"`, `"goTo"`, `"newLine"`,
/// `"newParagraph"`, `"fullStop"`, `"stopDictation"`, `"nextField"` or `"previousField"`.
#[must_use]
pub fn voice_command_json(command: VoiceCommand) -> Value {
    Value::from(match command {
        VoiceCommand::UndoLast => "undoLast",
        VoiceCommand::CorrectLast => "correctLast",
        VoiceCommand::Change => "change",
        VoiceCommand::NextRow => "nextRow",
        VoiceCommand::GoTo => "goTo",
        VoiceCommand::NewLine => "newLine",
        VoiceCommand::NewParagraph => "newParagraph",
        VoiceCommand::FullStop => "fullStop",
        VoiceCommand::StopDictation => "stopDictation",
        VoiceCommand::NextField => "nextField",
        VoiceCommand::PreviousField => "previousField",
    })
}

/// `{ kind, [key]: value }`.
fn with(kind: &str, key: &str, value: Value) -> Value {
    let mut map = serde_json::Map::new();
    let _none = map.insert("kind".to_owned(), Value::from(kind));
    let _none = map.insert(key.to_owned(), value);
    Value::Object(map)
}

/// A list of item ids.
fn item_ids(items: &[ItemId]) -> Value {
    Value::Array(items.iter().map(|item| Value::from(item.0)).collect())
}

/// `{ part, start, length, text, language, recogniser, confidence, doubt, gaps, times }`, and
/// `fromUnvoiced: true` for words written for a part the client heard no voice in.
fn phrase_json(phrase: &Phrase) -> Value {
    let mut value = json!({
        "part": phrase.part.0,
        "start": phrase.start.0,
        "length": phrase.length.0,
        "text": phrase.text.as_str(),
        "language": phrase.language,
        "recogniser": phrase.recogniser.0,
        "confidence": confidence_json(phrase.confidence),
        "doubt": doubt_json(phrase.doubt),
        "gaps": gaps_json(&phrase.gaps),
        "times": stretches_json(&phrase.times),
    });
    // Only when set, so a phrase of a part with a voice reads as it always has.
    if phrase.from_unvoiced
        && let Some(object) = value.as_object_mut()
    {
        let _old = object.insert("fromUnvoiced".to_owned(), Value::Bool(true));
    }
    value
}

/// `{ provisional, lowConfidence, unchecked, disputed, unasked }`.
pub(crate) fn doubt_json(doubt: Doubt) -> Value {
    json!({
        "provisional": doubt.provisional,
        "lowConfidence": doubt.low_confidence,
        "unchecked": doubt.unchecked,
        "disputed": doubt.disputed,
        "unasked": doubt.unasked,
    })
}

/// Where each word was said: a list of `{ from, to }` on the dictation's sound clock.
fn stretches_json(times: &[Stretch]) -> Value {
    let times = times.iter();
    Value::Array(
        times
            .map(|time| json!({ "from": time.from.0, "to": time.to.0 }))
            .collect(),
    )
}

/// A list of `{ from, to }` on the dictation's sound clock.
fn gaps_json(gaps: &[Gap]) -> Value {
    let gaps = gaps.iter();
    Value::Array(
        gaps.map(|gap| json!({ "from": gap.from.0, "to": gap.to.0 }))
            .collect(),
    )
}

/// `{ part, start, length, reason, gaps }`.
fn not_heard_json(not_heard: &NotHeard) -> Value {
    let reason = not_heard_reason_json(not_heard.reason);
    json!({
        "part": not_heard.part.0,
        "start": not_heard.start.0,
        "length": not_heard.length.0,
        "reason": reason,
        "gaps": gaps_json(&not_heard.gaps),
    })
}

/// `"noRecogniser"`, `"allFailed"`, `"tooManyGaps"`, `"tooShort"`, `"emptyAnswer"` or
/// `"unvoiced"` (silence).
pub(crate) fn not_heard_reason_json(reason: NotHeardReason) -> &'static str {
    match reason {
        NotHeardReason::NoRecogniser => "noRecogniser",
        NotHeardReason::AllFailed => "allFailed",
        NotHeardReason::TooManyGaps => "tooManyGaps",
        NotHeardReason::TooShort => "tooShort",
        NotHeardReason::EmptyAnswer => "emptyAnswer",
        NotHeardReason::Unvoiced => "unvoiced",
    }
}

/// `{ part, last, from, to }`: the run of parts `part` to `last` that never arrived; `to` is
/// `null` when the end is not known.
fn missing_json(missing: &Missing) -> Value {
    json!({
        "part": missing.part.0,
        "last": missing.last.0,
        "from": missing.from.0,
        "to": missing.to.map(|to| to.0),
    })
}

/// `{ revision, changes }`; a change is `{ kind: "added" | "replaced", item }` or
/// `{ kind: "removed", id }`.
fn placement_json(placement: &Placement) -> Value {
    let changes = placement.changes.iter().map(|change| match change {
        Change::Added(item) => json!({ "kind": "added", "item": item_json(item) }),
        Change::Replaced(item) => json!({ "kind": "replaced", "item": item_json(item) }),
        Change::Removed(id) => json!({ "kind": "removed", "id": id.0 }),
    });
    json!({
        "revision": placement.revision.0,
        "changes": changes.collect::<Vec<Value>>(),
    })
}

/// `{ id, owner, place, certainty, spans, text, disputes, forms }`.
#[must_use]
pub fn item_json(item: &Item) -> Value {
    let owner = match item.owner {
        Owner::Engine => "engine",
        Owner::Person => "person",
    };
    let disputes = item.disputes.iter().map(|question| question.0);
    json!({
        "id": item.id.0,
        "owner": owner,
        "place": place_json(&item.place),
        "certainty": certainty_json(item.certainty),
        "spans": spans_json(&item.spans),
        "text": item.text.as_str(),
        "disputes": disputes.collect::<Vec<u32>>(),
        "forms": item.forms.iter().map(form_json).collect::<Vec<Value>>(),
    })
}

/// `{ id, kind, part, words, text, options, recommended }`, the same keys for every kind, so a
/// page shows any question by `text` and `options`; `recommended` is the option two of three
/// hearings agree on, or `null`.
#[must_use]
pub fn question_json(question: &Question) -> Value {
    let kind = match question.kind {
        QuestionKind::HeardDifferently => "heardDifferently",
        QuestionKind::HeardOnce => "heardOnce",
        QuestionKind::NearHeading => "nearHeading",
    };
    let options = question.options.iter().map(|option| option.as_str());
    json!({
        "id": question.id.0,
        "kind": kind,
        "part": question.part.0,
        "words": word_range_json(question.words),
        "text": question.text(),
        "options": options.collect::<Vec<&str>>(),
        "recommended": question.recommended,
    })
}

#[cfg(test)]
mod tests {
    use shruti_core::{PartNo, Question, QuestionId, QuestionKind, Spoken, WordRange};

    use super::question_json;

    /// Every kind of question; the match fails to compile when a kind is added and not listed.
    fn every_kind() -> Vec<QuestionKind> {
        let listed = [
            QuestionKind::HeardDifferently,
            QuestionKind::HeardOnce,
            QuestionKind::NearHeading,
        ];
        for kind in listed {
            match kind {
                QuestionKind::HeardDifferently
                | QuestionKind::HeardOnce
                | QuestionKind::NearHeading => {}
            }
        }
        listed.to_vec()
    }

    // covers: REQ-DOUBT-016
    #[test]
    fn every_question_kind_has_the_same_keys_and_shows_its_text_and_options() {
        let mut shapes = Vec::new();
        for kind in every_kind() {
            let question = Question {
                id: QuestionId(0),
                kind,
                part: PartNo(1),
                words: WordRange { start: 0, end: 1 },
                options: vec![
                    Spoken::new("Sommery.".to_owned()),
                    Spoken::new("x".to_owned()),
                ],
                recommended: None,
            };
            let written = question_json(&question);
            let object = written.as_object().expect("an object");
            let keys: Vec<&String> = object.keys().collect();
            assert_eq!(written["text"], "Sommery.", "{kind:?}");
            assert_eq!(written["options"][1], "x", "{kind:?}");
            assert!(written["kind"].is_string(), "{kind:?}");
            shapes.push(keys.into_iter().cloned().collect::<Vec<String>>());
        }
        shapes.dedup();
        assert_eq!(shapes.len(), 1, "one shape for every kind: {shapes:?}");
    }
}
