//! Commands as JSON: `{ kind: "cut", part, partStart, length }`, `{ kind: "result", wish,
//! answer }` and the rest, with the answers to wishes inside them. Read from the host; written
//! too, so that a command can be shown and the reading is tested against the writing.

use serde_json::{Value, json};
use shruti_core::{
    Command, Frame, ItemId, PartNo, Proposal, ProposedItem, QuestionId, SampleOffset, Samples,
    Spoken, WishAnswer, WishFailed, WordTime,
};

use crate::reader::{JsonProblem, Object, elements, text};
use crate::settings::{field_json, read_field};
use crate::shapes::{
    certainty_json, confidence_json, focus_json, place_json, proposed_form_json, read_certainty,
    read_confidence, read_focus, read_place, read_proposed_form, read_reply, read_span,
    read_wish_id, reply_json, spans_json, unknown_kind, unknown_name, wish_id_json,
};

/// The kinds of command, as their `kind` tags.
const COMMAND_KINDS: [&str; 16] = [
    "sound",
    "cut",
    "discard",
    "pause",
    "unpause",
    "language",
    "focus",
    "undo",
    "answer",
    "edited",
    "lateText",
    "stop",
    "tick",
    "result",
    "placeAgain",
    "addField",
];

/// Reads a command.
pub fn read_command(value: &Value, path: &str) -> Result<Command, JsonProblem> {
    let kind = Object::kind_of(value, path)?;
    match kind {
        "sound" => read_frame(value, path).map(Command::Sound),
        "cut" => {
            let known = ["kind", "part", "partStart", "length", "voiced"];
            let object = Object::open(value, path, &known)?;
            Ok(Command::Cut {
                part: PartNo(object.whole("part")?),
                part_start: SampleOffset(object.whole("partStart")?),
                length: Samples(object.whole("length")?),
                voiced: object.bool_or("voiced", true)?,
            })
        }
        "discard" => {
            let object = Object::open(value, path, &["kind", "part"])?;
            let part = PartNo(object.whole("part")?);
            Ok(Command::Discard { part })
        }
        "focus" => {
            let object = Object::open(value, path, &["kind", "field", "row", "only"])?;
            read_focus(&object).map(Command::Focus)
        }
        "result" => read_result(value, path),
        "pause" | "unpause" | "tick" | "placeAgain" => read_bare(value, path, kind),
        _ => read_persons_command(value, path, kind),
    }
}

/// Reads a command that carries nothing but its kind.
fn read_bare(value: &Value, path: &str, kind: &str) -> Result<Command, JsonProblem> {
    let _object = Object::open(value, path, &["kind"])?;
    match kind {
        "pause" => Ok(Command::Pause),
        "unpause" => Ok(Command::Unpause),
        "placeAgain" => Ok(Command::PlaceAgain),
        _ => Ok(Command::Tick),
    }
}

/// Reads the commands of the person: language, undo, answer, edited, stop.
fn read_persons_command(value: &Value, path: &str, kind: &str) -> Result<Command, JsonProblem> {
    match kind {
        "language" => {
            let object = Object::open(value, path, &["kind", "code"])?;
            let code = object.string("code")?;
            Ok(Command::Language { code })
        }
        "undo" => {
            let object = Object::open(value, path, &["kind", "part"])?;
            let part = object.optional_whole("part")?.map(PartNo);
            Ok(Command::Undo { part })
        }
        "answer" => {
            let object = Object::open(value, path, &["kind", "question", "reply"])?;
            let reply = read_reply(object.required("reply")?, &object.path_of("reply"))?;
            let question = QuestionId(object.whole("question")?);
            Ok(Command::Answer { question, reply })
        }
        "edited" => {
            let object = Object::open(value, path, &["kind", "items"])?;
            let items = object.wholes("items")?.into_iter().map(ItemId).collect();
            Ok(Command::Edited { items })
        }
        "lateText" => {
            let object = Object::open(value, path, &["kind", "part", "text"])?;
            let part = PartNo(object.whole("part")?);
            let text = shruti_core::Spoken::new(object.string("text")?);
            Ok(Command::LateText { part, text })
        }
        "stop" => {
            let object = Object::open(value, path, &["kind", "nextPart"])?;
            let next_part = PartNo(object.whole("nextPart")?);
            Ok(Command::Stop { next_part })
        }
        "addField" => {
            let object = Object::open(value, path, &["kind", "field"])?;
            let field = read_field(object.required("field")?, &object.path_of("field"))?;
            Ok(Command::AddField { field })
        }
        _ => Err(unknown_kind(path, &COMMAND_KINDS)),
    }
}

/// Reads `{ kind: "sound", part, partStart, offset, pcm }`; `pcm` is an array of samples.
fn read_frame(value: &Value, path: &str) -> Result<Frame, JsonProblem> {
    let known = ["kind", "part", "partStart", "offset", "pcm"];
    let object = Object::open(value, path, &known)?;
    let pcm = object.array("pcm")?.into_iter().map(|(sample, at)| {
        let number = sample
            .as_i64()
            .and_then(|number| i16::try_from(number).ok());
        number.ok_or_else(|| JsonProblem::new(&at, "expected a sample from -32768 to 32767"))
    });
    Ok(Frame {
        part: PartNo(object.whole("part")?),
        part_start: SampleOffset(object.whole("partStart")?),
        offset: Samples(object.whole("offset")?),
        pcm: pcm.collect::<Result<Vec<i16>, JsonProblem>>()?,
    })
}

/// Reads `{ kind: "result", wish, answer }`.
fn read_result(value: &Value, path: &str) -> Result<Command, JsonProblem> {
    let object = Object::open(value, path, &["kind", "wish", "answer"])?;
    let wish = read_wish_id(object.required("wish")?, &object.path_of("wish"))?;
    let answer = read_answer(object.required("answer")?, &object.path_of("answer"))?;
    Ok(Command::Result { wish, answer })
}

/// Reads the answer to a wish.
pub fn read_answer(value: &Value, path: &str) -> Result<WishAnswer, JsonProblem> {
    match Object::kind_of(value, path)? {
        "heard" => {
            let known = ["kind", "text", "confidence", "provisional"];
            let object = Object::open(value, path, &known)?;
            Ok(WishAnswer::Heard {
                text: Spoken::new(object.string("text")?),
                confidence: read_confidence(&object, "confidence")?,
                provisional: object.bool_or("provisional", false)?,
            })
        }
        "heardTimed" => read_heard_timed(value, path),
        "live" => {
            let object = Object::open(value, path, &["kind", "text"])?;
            let text = Spoken::new(object.string("text")?);
            Ok(WishAnswer::Live { text })
        }
        "placed" => {
            let object = Object::open(value, path, &["kind", "items", "forms"])?;
            let items = object.array("items")?.into_iter();
            let items = items.map(|(item, at)| read_proposed_item(item, &at));
            let forms = object.array("forms")?.into_iter();
            let forms = forms.map(|(form, at)| read_proposed_form(form, &at));
            Ok(WishAnswer::Placed(Proposal {
                items: items.collect::<Result<Vec<_>, JsonProblem>>()?,
                forms: forms.collect::<Result<Vec<_>, JsonProblem>>()?,
            }))
        }
        "failed" => {
            let object = Object::open(value, path, &["kind", "why"])?;
            let why = read_wish_failed(object.required("why")?, &object.path_of("why"))?;
            Ok(WishAnswer::Failed(why))
        }
        _ => Err(unknown_kind(
            path,
            &["heard", "heardTimed", "live", "placed", "failed"],
        )),
    }
}

/// Reads `{ kind: "heardTimed", text, confidence, times, provisional? }`; a time is
/// `{ startMs, endMs }`.
fn read_heard_timed(value: &Value, path: &str) -> Result<WishAnswer, JsonProblem> {
    let known = ["kind", "text", "confidence", "times", "provisional"];
    let object = Object::open(value, path, &known)?;
    let times = elements(object.required("times")?, &object.path_of("times"))?;
    let times = times.into_iter().map(|(time, at)| {
        let time = Object::open(time, &at, &["startMs", "endMs"])?;
        Ok(WordTime {
            start_ms: time.whole("startMs")?,
            end_ms: time.whole("endMs")?,
        })
    });
    Ok(WishAnswer::HeardTimed {
        text: Spoken::new(object.string("text")?),
        confidence: read_confidence(&object, "confidence")?,
        times: times.collect::<Result<Vec<_>, JsonProblem>>()?,
        provisional: object.bool_or("provisional", false)?,
    })
}

/// Reads `{ keep, place, certainty, spans }`.
fn read_proposed_item(value: &Value, path: &str) -> Result<ProposedItem, JsonProblem> {
    let object = Object::open(value, path, &["keep", "place", "certainty", "spans"])?;
    let spans = elements(object.required("spans")?, &object.path_of("spans"))?;
    let spans = spans.into_iter().map(|(span, at)| read_span(span, &at));
    let certainty = match object.get("certainty") {
        Some(certainty) => read_certainty(certainty, &object.path_of("certainty"))?,
        None => shruti_core::Certainty::Certain,
    };
    Ok(ProposedItem {
        keep: object.optional_whole("keep")?.map(ItemId),
        place: read_place(object.required("place")?, &object.path_of("place"))?,
        certainty,
        spans: spans.collect::<Result<Vec<_>, JsonProblem>>()?,
    })
}

/// `"error"`, `"refused"` or `"unavailable"`.
#[must_use]
pub fn wish_failed_json(why: WishFailed) -> Value {
    Value::from(match why {
        WishFailed::Error => "error",
        WishFailed::Refused => "refused",
        WishFailed::Unavailable => "unavailable",
    })
}

/// Reads `"error"`, `"refused"` or `"unavailable"`.
fn read_wish_failed(value: &Value, path: &str) -> Result<WishFailed, JsonProblem> {
    match text(value, path)?.as_str() {
        "error" => Ok(WishFailed::Error),
        "refused" => Ok(WishFailed::Refused),
        "unavailable" => Ok(WishFailed::Unavailable),
        _ => Err(unknown_name(path, &["error", "refused", "unavailable"])),
    }
}

/// A command as JSON, the shape `read_command` reads.
#[must_use]
pub fn command_json(command: &Command) -> Value {
    match command {
        Command::Sound(frame) => frame_json(frame),
        Command::Cut {
            part,
            part_start,
            length,
            voiced,
        } => {
            let mut cut = json!({
                "kind": "cut", "part": part.0, "partStart": part_start.0, "length": length.0,
            });
            with_flag(&mut cut, ("voiced", *voiced), true);
            cut
        }
        Command::Discard { part } => json!({ "kind": "discard", "part": part.0 }),
        Command::Pause => json!({ "kind": "pause" }),
        Command::Unpause => json!({ "kind": "unpause" }),
        Command::Language { code } => json!({ "kind": "language", "code": code }),
        Command::Focus(focus) => tagged("focus", focus_json(focus)),
        Command::Undo { part } => json!({ "kind": "undo", "part": part.map(|part| part.0) }),
        Command::Answer { question, reply } => {
            json!({ "kind": "answer", "question": question.0, "reply": reply_json(reply) })
        }
        Command::Edited { items } => {
            let items: Vec<u64> = items.iter().map(|item| item.0).collect();
            json!({ "kind": "edited", "items": items })
        }
        Command::LateText { part, text } => {
            json!({ "kind": "lateText", "part": part.0, "text": text.as_str() })
        }
        Command::Stop { next_part } => json!({ "kind": "stop", "nextPart": next_part.0 }),
        Command::Tick => json!({ "kind": "tick" }),
        Command::Result { wish, answer } => {
            let (wish, answer) = (wish_id_json(*wish), wish_answer_json(answer));
            json!({ "kind": "result", "wish": wish, "answer": answer })
        }
        Command::PlaceAgain => json!({ "kind": "placeAgain" }),
        Command::AddField { field } => json!({ "kind": "addField", "field": field_json(field) }),
        Command::Reserve { .. } => reserve_json(command),
    }
}

/// The hub's own hold of parts for a replaced speaker, as written in logs (never read).
fn reserve_json(command: &Command) -> Value {
    let Command::Reserve {
        first,
        last,
        end,
        wait_ms,
    } = command
    else {
        return Value::Null;
    };
    json!({ "kind": "reserve", "first": first.0, "last": last.0, "end": end.0, "waitMs": wait_ms })
}

/// Adds a flag to an object only when it is not its default, so shapes stay as they were.
fn with_flag(object: &mut Value, (key, value): (&str, bool), default: bool) {
    if value != default {
        if let Some(map) = object.as_object_mut() {
            let _previous = map.insert(key.to_owned(), Value::Bool(value));
        }
    }
}

/// `{ kind: "sound", part, partStart, offset, pcm }`.
fn frame_json(frame: &Frame) -> Value {
    json!({
        "kind": "sound", "part": frame.part.0, "partStart": frame.part_start.0,
        "offset": frame.offset.0, "pcm": frame.pcm,
    })
}

/// The answer to a wish as JSON, the shape `read_answer` reads.
#[must_use]
pub fn wish_answer_json(answer: &WishAnswer) -> Value {
    match answer {
        WishAnswer::Heard {
            text,
            confidence,
            provisional,
        } => {
            let mut heard = json!({
                "kind": "heard", "text": text.as_str(), "confidence": confidence_json(*confidence),
            });
            with_flag(&mut heard, ("provisional", *provisional), false);
            heard
        }
        WishAnswer::HeardTimed {
            text,
            confidence,
            times,
            provisional,
        } => {
            let times = times
                .iter()
                .map(|time| json!({ "startMs": time.start_ms, "endMs": time.end_ms }));
            let mut heard = json!({
                "kind": "heardTimed", "text": text.as_str(),
                "confidence": confidence_json(*confidence), "times": times.collect::<Vec<_>>(),
            });
            with_flag(&mut heard, ("provisional", *provisional), false);
            heard
        }
        WishAnswer::Live { text } => json!({ "kind": "live", "text": text.as_str() }),
        WishAnswer::Placed(proposal) => {
            let items: Vec<Value> = proposal.items.iter().map(proposed_item_json).collect();
            let forms: Vec<Value> = proposal.forms.iter().map(proposed_form_json).collect();
            json!({ "kind": "placed", "items": items, "forms": forms })
        }
        WishAnswer::Failed(why) => json!({ "kind": "failed", "why": wish_failed_json(*why) }),
    }
}

/// `{ keep, place, certainty, spans }`.
fn proposed_item_json(item: &ProposedItem) -> Value {
    json!({
        "keep": item.keep.map(|keep| keep.0),
        "place": place_json(&item.place),
        "certainty": certainty_json(item.certainty),
        "spans": spans_json(&item.spans),
    })
}

/// An object with `kind` added in front of the others.
fn tagged(kind: &str, mut value: Value) -> Value {
    if let Value::Object(map) = &mut value {
        let _previous = map.insert("kind".to_owned(), Value::from(kind));
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{Certainty, Epoch, FieldId, Focus, Permille, Place, Reply, Source, Span};
    use shruti_core::{FieldDraft, WishId, WordRange};
    use shruti_core::{ProposedForm, Rule};

    fn answers() -> Vec<WishAnswer> {
        let mut answers = heard_answers();
        answers.extend(placed_answers());
        answers
    }

    fn placed_answers() -> Vec<WishAnswer> {
        let item = ProposedItem {
            keep: Some(ItemId(4)),
            place: Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            },
            certainty: Certainty::ToConfirm,
            spans: vec![Span {
                source: Source::Part(PartNo(0)),
                words: WordRange { start: 0, end: 3 },
            }],
        };
        vec![
            WishAnswer::Placed(Proposal {
                items: vec![item],
                forms: vec![ProposedForm {
                    item: 0,
                    rule: Rule::Number,
                    span: Span {
                        source: Source::Part(PartNo(0)),
                        words: WordRange { start: 1, end: 2 },
                    },
                }],
            }),
            WishAnswer::Placed(Proposal::default()),
            WishAnswer::Failed(WishFailed::Error),
            WishAnswer::Failed(WishFailed::Refused),
            WishAnswer::Failed(WishFailed::Unavailable),
        ]
    }

    fn heard_answers() -> Vec<WishAnswer> {
        vec![
            WishAnswer::Heard {
                text: Spoken::new("no water seen".to_owned()),
                confidence: Permille::new(870),
                provisional: false,
            },
            WishAnswer::Heard {
                text: Spoken::new(String::new()),
                confidence: None,
                provisional: true,
            },
            WishAnswer::HeardTimed {
                text: Spoken::new("no water".to_owned()),
                confidence: None,
                times: vec![
                    WordTime {
                        start_ms: 0,
                        end_ms: 300,
                    },
                    WordTime {
                        start_ms: 320,
                        end_ms: 700,
                    },
                ],
                provisional: true,
            },
            WishAnswer::Live {
                text: Spoken::new("no fl".to_owned()),
            },
        ]
    }

    fn commands() -> Vec<Command> {
        let wish = WishId {
            epoch: Epoch(0),
            number: 3,
        };
        let mut commands = sound_commands();
        commands.extend(persons_commands());
        commands.extend(host_commands());
        commands.extend(
            answers()
                .into_iter()
                .map(|answer| Command::Result { wish, answer }),
        );
        commands
    }

    fn sound_commands() -> Vec<Command> {
        vec![
            Command::Sound(Frame {
                part: PartNo(1),
                part_start: SampleOffset(16_000),
                offset: Samples(1_600),
                pcm: vec![-32_768, 0, 32_767],
            }),
            Command::Cut {
                part: PartNo(0),
                part_start: SampleOffset(0),
                length: Samples(16_000),
                voiced: false,
            },
            Command::Discard { part: PartNo(2) },
            Command::Pause,
            Command::Unpause,
            Command::Tick,
        ]
    }

    fn persons_commands() -> Vec<Command> {
        vec![
            Command::Language {
                code: "en".to_owned(),
            },
            Command::Focus(Focus {
                field: Some(FieldId("notes".to_owned())),
                row: 0,
                only: false,
            }),
            Command::Focus(Focus::default()),
            Command::Undo { part: None },
            Command::Undo {
                part: Some(PartNo(1)),
            },
            Command::Answer {
                question: QuestionId(0),
                reply: Reply::Choose(1),
            },
            Command::Edited {
                items: vec![ItemId(0), ItemId(2)],
            },
            Command::LateText {
                part: PartNo(1),
                text: shruti_core::Spoken::new("crack in the left window".to_owned()),
            },
            Command::Stop {
                next_part: PartNo(3),
            },
        ]
    }

    fn host_commands() -> Vec<Command> {
        vec![
            Command::PlaceAgain,
            Command::AddField {
                field: FieldDraft::plain("extra"),
            },
            Command::AddField {
                field: FieldDraft {
                    id: "parts".to_owned(),
                    fields: vec![
                        FieldDraft::plain("part"),
                        FieldDraft {
                            id: "count".to_owned(),
                            holds_alone: true,
                            words: vec!["twelve".to_owned()],
                            names: vec![("en".to_owned(), "count".to_owned())],
                            fields: vec![FieldDraft::plain("deeper")],
                        },
                    ],
                    ..FieldDraft::default()
                },
            },
        ]
    }

    // covers: REQ-AGAIN-001, REQ-LAYOUT-001
    #[test]
    fn place_again_and_add_field_read_with_paths() {
        let again = json!({ "kind": "placeAgain" });
        assert_eq!(read_command(&again, "command"), Ok(Command::PlaceAgain));
        let add = json!({ "kind": "addField", "field": { "id": "extra" } });
        assert_eq!(
            read_command(&add, "command"),
            Ok(Command::AddField {
                field: FieldDraft::plain("extra")
            })
        );
        let cases = [
            (json!({ "kind": "placeAgain", "now": 1 }), "command"),
            (json!({ "kind": "addField" }), "command.field"),
            (
                json!({ "kind": "addField", "field": { "id": 3 } }),
                "command.field.id",
            ),
            (
                json!({ "kind": "addField", "field": { "id": "g", "fields": [{ "idd": "x" }] } }),
                "command.field.fields[0]",
            ),
        ];
        for (value, path) in cases {
            let problem = read_command(&value, "command").unwrap_err();
            assert_eq!(problem.path, path, "{value}");
        }
    }

    #[test]
    fn every_command_reads_back_as_written() {
        for command in commands() {
            let written = command_json(&command);
            assert_eq!(read_command(&written, "command"), Ok(command), "{written}");
            let text = written.to_string();
            let parsed = crate::reader::parse(&text, "command").unwrap();
            assert_eq!(
                command_json(&read_command(&parsed, "command").unwrap()),
                written
            );
        }
    }

    #[test]
    fn the_brief_examples_read() {
        let cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 16000 });
        assert!(matches!(
            read_command(&cut, "command"),
            Ok(Command::Cut { voiced: true, .. })
        ));
        let result = json!({
            "kind": "result", "wish": { "epoch": 0, "number": 3 },
            "answer": { "kind": "heard", "text": "no water", "confidence": 870 },
        });
        assert!(matches!(
            read_command(&result, "command"),
            Ok(Command::Result {
                answer: WishAnswer::Heard {
                    provisional: false,
                    ..
                },
                ..
            })
        ));
    }

    // covers: REQ-QUIET-006
    #[test]
    fn a_silent_cut_and_a_provisional_answer_read() {
        let cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 1600,
            "voiced": false });
        assert!(matches!(
            read_command(&cut, "command"),
            Ok(Command::Cut { voiced: false, .. })
        ));
        let answer = json!({ "kind": "heard", "text": "no", "provisional": true });
        assert!(matches!(
            read_answer(&answer, "answer"),
            Ok(WishAnswer::Heard {
                provisional: true,
                ..
            })
        ));
    }

    #[test]
    fn optional_keys_take_their_defaults() {
        let item = json!({
            "place": { "kind": "notPlaced" },
            "spans": [{
                "source": { "kind": "part", "part": 0 },
                "words": { "start": 0, "end": 1 },
            }],
        });
        let read = read_proposed_item(&item, "item").unwrap();
        assert_eq!((read.keep, read.certainty), (None, Certainty::Certain));
        let focus = json!({ "kind": "focus" });
        let read = read_command(&focus, "command").unwrap();
        assert_eq!(read, Command::Focus(Focus::default()));
    }

    #[test]
    fn bad_commands_are_problems_with_paths() {
        let cases = [
            (json!({ "kind": "jump" }), "command.kind"),
            (
                json!({ "kind": "cut", "part": 0, "partStart": 0 }),
                "command.length",
            ),
            (
                json!({ "kind": "sound", "part": 0, "partStart": 0, "offset": 0, "pcm": [40000] }),
                "command.pcm[0]",
            ),
            (
                json!({ "kind": "result", "wish": { "epoch": 0, "number": 1 },
                "answer": { "kind": "heard", "text": "x", "confidence": 1001 } }),
                "command.answer.confidence",
            ),
            (json!({ "kind": "tick", "now": 5 }), "command"),
            (json!([1, 2]), "command"),
        ];
        for (value, path) in cases {
            assert_eq!(
                read_command(&value, "command").unwrap_err().path,
                path,
                "{value}"
            );
        }
    }
}
