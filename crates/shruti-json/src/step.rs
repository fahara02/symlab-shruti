//! A step as JSON: `{ answer, events, wishes, live, notes, failures, nextDeadline }`. The sound of
//! a wish is not in it: the host asks for it with `wishSound(id)`, and `samples` says how long it
//! is.

use serde_json::{Value, json};
use shruti_core::{
    Answer, AnswerFault, Failure, Ignored, LiveWords, Note, PlacementFault, Refused, Step, Wish,
};

use crate::command::wish_failed_json;
use crate::event::event_json;
use crate::shapes::wish_id_json;

/// A step.
#[must_use]
pub fn step_json(step: &Step) -> Value {
    json!({
        "answer": answer_json(&step.answer),
        "events": step.events.iter().map(event_json).collect::<Vec<Value>>(),
        "wishes": step.wishes.iter().map(wish_json).collect::<Vec<Value>>(),
        "live": step.live.iter().map(live_words_json).collect::<Vec<Value>>(),
        "notes": step.notes.iter().map(note_json).collect::<Vec<Value>>(),
        "failures": step.failures.iter().map(failure_json).collect::<Vec<Value>>(),
        "nextDeadline": step.next_deadline.map(|at| at.0),
    })
}

/// The answer to a command: `{ kind: "taken" }`, `{ kind: "alreadyHad" }`,
/// `{ kind: "ignored", why }`, `{ kind: "refused", why: { kind, … } }` or
/// `{ kind: "fault", rule }`.
#[must_use]
pub fn answer_json(answer: &Answer) -> Value {
    match answer {
        Answer::Taken => json!({ "kind": "taken" }),
        Answer::AlreadyHad => json!({ "kind": "alreadyHad" }),
        Answer::Ignored(why) => json!({ "kind": "ignored", "why": ignored_json(*why) }),
        Answer::Refused(why) => json!({ "kind": "refused", "why": refused_json(*why) }),
        Answer::Fault(fault) => json!({ "kind": "fault", "rule": fault.rule }),
    }
}

/// `"unknownWish"`, `"lateAnswer"` or `"wrongKind"`.
fn ignored_json(why: Ignored) -> Value {
    Value::from(match why {
        Ignored::UnknownWish => "unknownWish",
        Ignored::LateAnswer => "lateAnswer",
        Ignored::WrongKind => "wrongKind",
        Ignored::PlacementOff => "placementOff",
    })
}

/// Why a command was refused, as `{ kind, … }`.
fn refused_json(why: Refused) -> Value {
    match why {
        Refused::Gap { expected } => json!({ "kind": "gap", "expected": expected.0 }),
        Refused::OverLimit { limit } => json!({ "kind": "overLimit", "limit": limit }),
        Refused::Conflict { rule } => json!({ "kind": "conflict", "rule": rule }),
        Refused::Finished => json!({ "kind": "finished" }),
        Refused::Stopping => json!({ "kind": "stopping" }),
        Refused::Paused => json!({ "kind": "paused" }),
        Refused::PastCut => json!({ "kind": "pastCut" }),
        Refused::UnknownPart => json!({ "kind": "unknownPart" }),
        Refused::UnknownQuestion => json!({ "kind": "unknownQuestion" }),
        Refused::UnknownLanguage => json!({ "kind": "unknownLanguage" }),
        Refused::UnknownField => json!({ "kind": "unknownField" }),
        Refused::NothingToUndo => json!({ "kind": "nothingToUndo" }),
        Refused::BadField => json!({ "kind": "badField" }),
    }
}

/// A wish: `hear`, `readLive`, `place` or `forget`.
#[must_use]
pub fn wish_json(wish: &Wish) -> Value {
    match wish {
        Wish::Hear(hear) => json!({
            "kind": "hear",
            "id": wish_id_json(hear.id),
            "part": hear.part.0,
            "recogniser": hear.recogniser.0,
            "language": hear.language,
            "words": hear.words.as_ref(),
            "sampleRate": hear.sample_rate.0,
            "samples": hear.sound.len(),
            "until": hear.until.0,
            "second": hear.second,
            "requestKey": hear.request_key.to_string(),
        }),
        Wish::ReadLive(live) => json!({
            "kind": "readLive",
            "id": wish_id_json(live.id),
            "part": live.part.0,
            "language": live.language,
            "sampleRate": live.sample_rate.0,
            "samples": live.sound.len(),
            "until": live.until.0,
        }),
        Wish::Place(place) => json!({
            "kind": "place",
            "id": wish_id_json(place.id),
            "ownerRevision": place.owner_revision.0,
            "until": place.until.0,
            "refused": place.refused.map(placement_fault_json),
        }),
        Wish::Forget(id) => json!({ "kind": "forget", "id": wish_id_json(*id) }),
    }
}

/// `{ part, settled, moving }`.
#[must_use]
pub fn live_words_json(live: &LiveWords) -> Value {
    json!({
        "part": live.part.0,
        "settled": live.settled.as_str(),
        "moving": live.moving.as_str(),
    })
}

/// `{ kind: "cutByEngine", part, length }` or `{ kind: "sendAgainFrom", part, offset }`.
#[must_use]
pub fn note_json(note: &Note) -> Value {
    match note {
        Note::CutByEngine { part, length } => {
            json!({ "kind": "cutByEngine", "part": part.0, "length": length.0 })
        }
        Note::SendAgainFrom { part, offset } => {
            json!({ "kind": "sendAgainFrom", "part": part.0, "offset": offset.0 })
        }
    }
}

/// A fault of the world met on the way, as `{ kind, … }`.
#[must_use]
pub fn failure_json(failure: &Failure) -> Value {
    match failure {
        Failure::HearingFailed {
            part,
            recogniser,
            why,
        } => json!({
            "kind": "hearingFailed", "part": part.0, "recogniser": recogniser.0,
            "why": wish_failed_json(*why),
        }),
        Failure::AnswerRefused {
            part,
            recogniser,
            why,
        } => json!({
            "kind": "answerRefused", "part": part.0, "recogniser": recogniser.0,
            "why": answer_fault_json(*why),
        }),
        Failure::HearingTimedOut { part, recogniser } => json!({
            "kind": "hearingTimedOut", "part": part.0, "recogniser": recogniser.0,
        }),
        Failure::LiveFailed { part } => json!({ "kind": "liveFailed", "part": part.0 }),
        Failure::PlacementRefused { why } => {
            json!({ "kind": "placementRefused", "why": placement_fault_json(*why) })
        }
        Failure::PlacementFailed { wish } => {
            json!({ "kind": "placementFailed", "wish": wish_id_json(*wish) })
        }
        Failure::WordsNotCovered { count } => json!({ "kind": "wordsNotCovered", "count": count }),
    }
}

/// Why a recogniser's answer was refused, as a name such as `"tooLong"` or `"phantom"`.
#[must_use]
pub fn answer_fault_json(why: AnswerFault) -> Value {
    Value::from(match why {
        AnswerFault::TooLong => "tooLong",
        AnswerFault::TooManyWords => "tooManyWords",
        AnswerFault::ForeignScript => "foreignScript",
        AnswerFault::ControlCharacters => "controlCharacters",
        AnswerFault::BadTimes => "badTimes",
        AnswerFault::Phantom => "phantom",
        AnswerFault::Repeats => "repeats",
    })
}

/// Why a placement was refused, as a name such as `"stale"` or `"wordTwice"`.
#[must_use]
pub fn placement_fault_json(why: PlacementFault) -> Value {
    Value::from(match why {
        PlacementFault::Stale => "stale",
        PlacementFault::UnknownField => "unknownField",
        PlacementFault::BadRow => "badRow",
        PlacementFault::EmptySpan => "emptySpan",
        PlacementFault::SpanOutOfRange => "spanOutOfRange",
        PlacementFault::SourceGone => "sourceGone",
        PlacementFault::WordTwice => "wordTwice",
        PlacementFault::SplitsDecisive => "splitsDecisive",
        PlacementFault::PersonsWords => "personsWords",
        PlacementFault::UnknownItem => "unknownItem",
        PlacementFault::PersonsItem => "personsItem",
        PlacementFault::KeptTwice => "keptTwice",
        PlacementFault::TooMany => "tooMany",
        PlacementFault::FormOutsideItem => "formOutsideItem",
        PlacementFault::RuleDoesNotApply => "ruleDoesNotApply",
    })
}
