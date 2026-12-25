//! The check before signing and the history, as JSON. `readiness_json` mirrors
//! `shruti_core::Readiness`; `history_json` is a list of `{ seq, at, kind, … }`, one entry per
//! line of `shruti_core::history`, with the same `kind` names as events where they match.

use serde_json::{Value, json};
use shruti_core::{Happened, HistoryEntry, PartNo, Readiness};

use crate::event::{doubt_json, not_heard_reason_json, voice_command_json};
use crate::shapes::{certainty_json, focus_json, place_json, reply_json, span_json};
use crate::step::placement_fault_json;

/// `{ ready, broken, questions, toConfirm, notPlaced, shownNotPlaced, instructions, notHeard,
/// missing, beingHeard, awaited }`; a run of parts is `{ first, last }`, `awaited` may be `null`.
#[must_use]
pub fn readiness_json(readiness: &Readiness) -> Value {
    let ids = |ids: &[shruti_core::ItemId]| ids.iter().map(|id| id.0).collect::<Vec<u64>>();
    let parts = |parts: &[PartNo]| parts.iter().map(|part| part.0).collect::<Vec<u32>>();
    let run = |(first, last): (PartNo, PartNo)| json!({ "first": first.0, "last": last.0 });
    json!({
        "ready": readiness.ready,
        "broken": readiness.broken,
        "questions": readiness.questions.iter().map(|id| id.0).collect::<Vec<u32>>(),
        "toConfirm": ids(&readiness.to_confirm),
        "notPlaced": readiness.not_placed.iter().map(span_json).collect::<Vec<Value>>(),
        "shownNotPlaced": ids(&readiness.shown_not_placed),
        "instructions": ids(&readiness.instructions),
        "notHeard": parts(&readiness.not_heard),
        "missing": readiness.missing.iter().copied().map(run).collect::<Vec<Value>>(),
        "beingHeard": parts(&readiness.being_heard),
        "awaited": readiness.awaited.map(run),
    })
}

/// The history: one `{ seq, at, kind, … }` per entry, in order.
#[must_use]
pub fn history_json(entries: &[HistoryEntry]) -> Value {
    let entry = |entry: &HistoryEntry| {
        let mut value = happened_json(&entry.what);
        if let Value::Object(map) = &mut value {
            let _none = map.insert("seq".to_owned(), Value::from(entry.seq.0));
            let _none = map.insert("at".to_owned(), Value::from(entry.at.0));
        }
        value
    };
    Value::Array(entries.iter().map(entry).collect())
}

/// One entry without its number and moment.
fn happened_json(what: &Happened) -> Value {
    let found = text_json(what)
        .or_else(|| plain_json(what))
        .or_else(|| person_json(what));
    found.unwrap_or(Value::Null)
}

/// The entries that carry heard or placed text; `None` for the others.
fn text_json(what: &Happened) -> Option<Value> {
    match what {
        Happened::Heard { .. } => heard_json(what),
        Happened::Placed {
            item,
            place,
            text,
            certainty,
            new,
        } => Some(json!({
            "kind": "placed", "item": item.0, "place": place_json(place), "text": text.as_str(),
            "certainty": certainty_json(*certainty), "new": new,
        })),
        Happened::Asked { .. } => asked_json(what),
        Happened::Corrected { .. } | Happened::LateText { .. } | Happened::NotCarriedOut { .. } => {
            change_json(what)
        }
        Happened::Started { .. } | Happened::Rebuilt { .. } | Happened::NotHeard { .. } => None,
        Happened::Discarded { .. } | Happened::Missing { .. } | Happened::LanguageSet { .. } => {
            None
        }
        Happened::FocusSet(_) | Happened::Paused(_) | Happened::Removed { .. } => None,
        Happened::Undone { .. } | Happened::Edited { .. } | Happened::Answered { .. } => None,
        Happened::Spoken { .. } | Happened::LeftNotPlaced { .. } | Happened::Stopping { .. } => {
            None
        }
        Happened::Finished { .. } | Happened::PlaceAsked | Happened::FieldAdded { .. } => None,
    }
}

/// A heard phrase; `None` for any other entry.
fn heard_json(what: &Happened) -> Option<Value> {
    let Happened::Heard {
        part,
        language,
        recogniser,
        text,
        doubt,
    } = what
    else {
        return None;
    };
    Some(json!({
        "kind": "heard", "part": part.0, "language": language, "recogniser": recogniser.0,
        "text": text.as_str(), "doubt": doubt_json(*doubt),
    }))
}

/// A spoken correction, the late text of a part not heard, or a spoken change not carried out
/// with why; `None` for any other entry.
fn change_json(what: &Happened) -> Option<Value> {
    if let Some(corrected) = corrected_json(what) {
        return Some(corrected);
    }
    if let Happened::LateText { part, text } = what {
        return Some(json!({ "kind": "lateText", "part": part.0, "text": text.as_str() }));
    }
    let Happened::NotCarriedOut {
        part,
        command,
        reason,
    } = what
    else {
        return None;
    };
    Some(json!({
        "kind": "notCarriedOut", "part": part.0, "command": voice_command_json(*command),
        "reason": crate::event::not_carried_out_json(reason),
    }))
}

/// A spoken correction with both texts; `None` for any other entry.
fn corrected_json(what: &Happened) -> Option<Value> {
    let Happened::Corrected {
        target,
        replaced,
        with,
    } = what
    else {
        return None;
    };
    Some(json!({
        "kind": "corrected", "target": span_json(target), "replaced": replaced.as_str(),
        "with": with.as_str(),
    }))
}

/// A question asked; `None` for any other entry.
fn asked_json(what: &Happened) -> Option<Value> {
    let Happened::Asked {
        question,
        kind,
        part,
        options,
        recommended,
    } = what
    else {
        return None;
    };
    Some(json!({
        "kind": "asked", "question": question.0, "part": part.0,
        "questionKind": question_kind(*kind),
        "text": options.first().map_or("", |option| option.as_str()),
        "options": options.iter().map(|option| option.as_str()).collect::<Vec<&str>>(),
        "recommended": recommended,
    }))
}

/// `"heardDifferently"`, `"heardOnce"` or `"nearHeading"`.
fn question_kind(kind: shruti_core::QuestionKind) -> &'static str {
    match kind {
        shruti_core::QuestionKind::HeardDifferently => "heardDifferently",
        shruti_core::QuestionKind::HeardOnce => "heardOnce",
        shruti_core::QuestionKind::NearHeading => "nearHeading",
    }
}

/// The entries that carry no text of their own; `None` for the others.
fn plain_json(what: &Happened) -> Option<Value> {
    Some(match what {
        Happened::Started { language } => json!({ "kind": "started", "language": language }),
        Happened::Rebuilt { epoch } => json!({ "kind": "rebuilt", "epoch": epoch.0 }),
        Happened::NotHeard { part, reason } => json!({
            "kind": "notHeard", "part": part.0, "reason": not_heard_reason_json(*reason),
        }),
        Happened::Discarded { part } => json!({ "kind": "discarded", "part": part.0 }),
        Happened::Missing { first, last } => {
            json!({ "kind": "missing", "first": first.0, "last": last.0 })
        }
        Happened::LanguageSet { from, code } => {
            json!({ "kind": "languageSet", "from": from.0, "code": code })
        }
        Happened::FocusSet(focus) => json!({ "kind": "focusSet", "focus": focus_json(focus) }),
        Happened::Paused(paused) => json!({ "kind": if *paused { "paused" } else { "unpaused" } }),
        Happened::Removed { item } => json!({ "kind": "removed", "item": item.0 }),
        Happened::PlaceAsked => json!({ "kind": "placeAsked" }),
        Happened::FieldAdded { field } => json!({ "kind": "fieldAdded", "field": field.0 }),
        Happened::Heard { .. } | Happened::Placed { .. } | Happened::Asked { .. } => return None,
        Happened::Corrected { .. } | Happened::Undone { .. } | Happened::Edited { .. } => {
            return None;
        }
        Happened::Answered { .. } | Happened::Spoken { .. } | Happened::LeftNotPlaced { .. } => {
            return None;
        }
        Happened::Stopping { .. } | Happened::Finished { .. } => return None,
        Happened::LateText { .. } | Happened::NotCarriedOut { .. } => return None,
    })
}

/// The person's entries and the end; `None` for the others, mapped elsewhere.
fn person_json(what: &Happened) -> Option<Value> {
    let ids = |ids: &[shruti_core::ItemId]| ids.iter().map(|id| id.0).collect::<Vec<u64>>();
    Some(match what {
        Happened::Undone { part, kept } => {
            json!({ "kind": "undone", "part": part.0, "kept": ids(kept) })
        }
        Happened::Edited { items } => json!({ "kind": "edited", "items": ids(items) }),
        Happened::Answered { question, reply } => {
            json!({ "kind": "answered", "question": question.0, "reply": reply_json(reply) })
        }
        Happened::Spoken { part, command } => json!({
            "kind": "spoken", "part": part.0, "command": voice_command_json(*command),
        }),
        Happened::LeftNotPlaced { why } => {
            json!({ "kind": "leftNotPlaced", "why": placement_fault_json(*why) })
        }
        Happened::Stopping { next_part } => {
            json!({ "kind": "stopping", "nextPart": next_part.0 })
        }
        Happened::Finished { phrases, revision } => {
            json!({ "kind": "finished", "phrases": phrases, "revision": revision.0 })
        }
        Happened::Started { .. } | Happened::Rebuilt { .. } | Happened::NotHeard { .. } => {
            return None;
        }
        Happened::Discarded { .. } | Happened::Missing { .. } | Happened::LanguageSet { .. } => {
            return None;
        }
        Happened::FocusSet(_) | Happened::Paused(_) | Happened::Removed { .. } => return None,
        Happened::Heard { .. } | Happened::Placed { .. } | Happened::Asked { .. } => return None,
        Happened::Corrected { .. } | Happened::PlaceAsked | Happened::FieldAdded { .. } => {
            return None;
        }
        Happened::LateText { .. } | Happened::NotCarriedOut { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{history_json, readiness_json};
    use shruti_core::*;

    #[test]
    fn a_fresh_dictation_is_ready_and_its_history_starts() {
        let mut draft = SettingsDraft {
            language: "en".to_owned(),
            ..SettingsDraft::default()
        };
        draft
            .languages
            .push(LanguageDraft::new("en", &[Script::Latin]));
        draft.recognisers.push(RecogniserDraft::new("local"));
        let (dictation, _) = Dictation::start(Settings::check(&draft).unwrap(), TimeMs(0));
        let readiness = readiness_json(&dictation.readiness());
        assert_eq!(readiness["ready"], true);
        assert_eq!(readiness["awaited"], serde_json::Value::Null);
        let lines = history_json(&history(dictation.events()));
        assert_eq!(lines[0]["kind"], "started");
        assert_eq!(lines[0]["seq"], 1);
    }
}
