//! JSON shapes that travel both ways: in commands from the host and in steps, events and the
//! board back to it. Each type has its writer and its reader side by side, so the two cannot
//! drift apart; the unit tests read back what was written.

use serde_json::{Value, json};
use shruti_core::{
    AmendmentNo, Certainty, Epoch, FieldId, Focus, Form, PartNo, Permille, Place, ProposedForm,
    Reply, Rule, Source, Span, Spoken, WishId, WordRange,
};

use crate::reader::{JsonProblem, Object, text, whole_value};

/// `{ epoch, number }`.
#[must_use]
pub fn wish_id_json(id: WishId) -> Value {
    json!({ "epoch": id.epoch.0, "number": id.number })
}

/// Reads `{ epoch, number }`.
pub fn read_wish_id(value: &Value, path: &str) -> Result<WishId, JsonProblem> {
    let object = Object::open(value, path, &["epoch", "number"])?;
    Ok(WishId {
        epoch: Epoch(object.whole("epoch")?),
        number: object.whole("number")?,
    })
}

/// `{ kind: "part", part }` or `{ kind: "amendment", amendment }`.
#[must_use]
pub fn source_json(source: Source) -> Value {
    match source {
        Source::Part(part) => json!({ "kind": "part", "part": part.0 }),
        Source::Amendment(number) => json!({ "kind": "amendment", "amendment": number.0 }),
    }
}

/// Reads a source.
pub fn read_source(value: &Value, path: &str) -> Result<Source, JsonProblem> {
    match Object::kind_of(value, path)? {
        "part" => {
            let object = Object::open(value, path, &["kind", "part"])?;
            Ok(Source::Part(PartNo(object.whole("part")?)))
        }
        "amendment" => {
            let object = Object::open(value, path, &["kind", "amendment"])?;
            Ok(Source::Amendment(AmendmentNo(object.whole("amendment")?)))
        }
        _ => Err(unknown_kind(path, &["part", "amendment"])),
    }
}

/// `{ start, end }`: words from `start` up to, not including, `end`.
#[must_use]
pub fn word_range_json(range: WordRange) -> Value {
    json!({ "start": range.start, "end": range.end })
}

/// Reads `{ start, end }`.
pub fn read_word_range(value: &Value, path: &str) -> Result<WordRange, JsonProblem> {
    let object = Object::open(value, path, &["start", "end"])?;
    Ok(WordRange {
        start: object.whole("start")?,
        end: object.whole("end")?,
    })
}

/// `{ source, words }`.
#[must_use]
pub fn span_json(span: &Span) -> Value {
    json!({ "source": source_json(span.source), "words": word_range_json(span.words) })
}

/// Reads `{ source, words }`.
pub fn read_span(value: &Value, path: &str) -> Result<Span, JsonProblem> {
    let object = Object::open(value, path, &["source", "words"])?;
    Ok(Span {
        source: read_source(object.required("source")?, &object.path_of("source"))?,
        words: read_word_range(object.required("words")?, &object.path_of("words"))?,
    })
}

/// A list of spans.
#[must_use]
pub fn spans_json(spans: &[Span]) -> Value {
    Value::Array(spans.iter().map(span_json).collect())
}

/// `{ kind: "field", field, row }` or `{ kind: "notPlaced" }`.
#[must_use]
pub fn place_json(place: &Place) -> Value {
    match place {
        Place::Field { field, row } => json!({ "kind": "field", "field": field.0, "row": row }),
        Place::NotPlaced => json!({ "kind": "notPlaced" }),
        Place::Instruction => json!({ "kind": "instruction" }),
    }
}

/// Reads a place.
pub fn read_place(value: &Value, path: &str) -> Result<Place, JsonProblem> {
    match Object::kind_of(value, path)? {
        "field" => {
            let object = Object::open(value, path, &["kind", "field", "row"])?;
            Ok(Place::Field {
                field: FieldId(object.string("field")?),
                row: object.whole_or("row", 0)?,
            })
        }
        "notPlaced" => {
            let _object = Object::open(value, path, &["kind"])?;
            Ok(Place::NotPlaced)
        }
        "instruction" => {
            let _object = Object::open(value, path, &["kind"])?;
            Ok(Place::Instruction)
        }
        _ => Err(unknown_kind(path, &["field", "notPlaced", "instruction"])),
    }
}

/// `"certain"` or `"toConfirm"`.
#[must_use]
pub fn certainty_json(certainty: Certainty) -> Value {
    Value::from(match certainty {
        Certainty::Certain => "certain",
        Certainty::ToConfirm => "toConfirm",
    })
}

/// Reads `"certain"` or `"toConfirm"`.
pub fn read_certainty(value: &Value, path: &str) -> Result<Certainty, JsonProblem> {
    match text(value, path)?.as_str() {
        "certain" => Ok(Certainty::Certain),
        "toConfirm" => Ok(Certainty::ToConfirm),
        _ => Err(unknown_name(path, &["certain", "toConfirm"])),
    }
}

/// `{ kind: "choose", option }`, `{ kind: "typed", text }` or `{ kind: "dismiss" }`.
#[must_use]
pub fn reply_json(reply: &Reply) -> Value {
    match reply {
        Reply::Choose(option) => json!({ "kind": "choose", "option": option }),
        Reply::Typed(typed) => json!({ "kind": "typed", "text": typed.as_str() }),
        Reply::Dismiss => json!({ "kind": "dismiss" }),
    }
}

/// Reads a reply.
pub fn read_reply(value: &Value, path: &str) -> Result<Reply, JsonProblem> {
    match Object::kind_of(value, path)? {
        "choose" => {
            let object = Object::open(value, path, &["kind", "option"])?;
            Ok(Reply::Choose(object.whole("option")?))
        }
        "typed" => {
            let object = Object::open(value, path, &["kind", "text"])?;
            Ok(Reply::Typed(Spoken::new(object.string("text")?)))
        }
        "dismiss" => {
            let _object = Object::open(value, path, &["kind"])?;
            Ok(Reply::Dismiss)
        }
        _ => Err(unknown_kind(path, &["choose", "typed", "dismiss"])),
    }
}

/// `{ field, row, only }`; `field` is `null` when there is no cursor.
#[must_use]
pub fn focus_json(focus: &Focus) -> Value {
    let field = focus.field.as_ref().map(|field| field.0.as_str());
    json!({ "field": field, "row": focus.row, "only": focus.only })
}

/// Reads the fields of a focus from `object`, which may hold other keys too.
pub fn read_focus(object: &Object<'_>) -> Result<Focus, JsonProblem> {
    Ok(Focus {
        field: object.optional_string("field")?.map(FieldId),
        row: object.whole_or("row", 0)?,
        only: object.bool_or("only", false)?,
    })
}

/// The names of the rules, in the order of `Rule`.
const RULE_NAMES: [&str; 5] = ["number", "unit", "newLine", "newParagraph", "fullStop"];

/// `"number"`, `"unit"`, `"newLine"`, `"newParagraph"` or `"fullStop"`.
#[must_use]
pub fn rule_json(rule: Rule) -> Value {
    Value::from(match rule {
        Rule::Number => "number",
        Rule::Unit => "unit",
        Rule::NewLine => "newLine",
        Rule::NewParagraph => "newParagraph",
        Rule::FullStop => "fullStop",
    })
}

/// Reads a rule by its name.
pub fn read_rule(value: &Value, path: &str) -> Result<Rule, JsonProblem> {
    match text(value, path)?.as_str() {
        "number" => Ok(Rule::Number),
        "unit" => Ok(Rule::Unit),
        "newLine" => Ok(Rule::NewLine),
        "newParagraph" => Ok(Rule::NewParagraph),
        "fullStop" => Ok(Rule::FullStop),
        _ => Err(unknown_name(path, &RULE_NAMES)),
    }
}

/// `{ item, rule, span }`: a rule a placer asks for, for a span of its item at `item`.
#[must_use]
pub fn proposed_form_json(form: &ProposedForm) -> Value {
    json!({ "item": form.item, "rule": rule_json(form.rule), "span": span_json(&form.span) })
}

/// Reads `{ item, rule, span }`.
pub fn read_proposed_form(value: &Value, path: &str) -> Result<ProposedForm, JsonProblem> {
    let object = Object::open(value, path, &["item", "rule", "span"])?;
    Ok(ProposedForm {
        item: object.whole("item")?,
        rule: read_rule(object.required("rule")?, &object.path_of("rule"))?,
        span: read_span(object.required("span")?, &object.path_of("span"))?,
    })
}

/// `{ rule, span, written }`: words an item writes by a rule, and what the rule wrote.
#[must_use]
pub fn form_json(form: &Form) -> Value {
    json!({
        "rule": rule_json(form.rule),
        "span": span_json(&form.span),
        "written": form.written.as_str(),
    })
}

/// A confidence in thousandths, or `null`.
#[must_use]
pub fn confidence_json(confidence: Option<Permille>) -> Value {
    confidence.map_or(Value::Null, |value| Value::from(value.get()))
}

/// Reads a confidence from 0 to 1000, or `None` when it is missing or `null`.
pub fn read_confidence(object: &Object<'_>, key: &str) -> Result<Option<Permille>, JsonProblem> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    let path = object.path_of(key);
    let checked = whole_value::<u16>(value, &path)
        .ok()
        .and_then(Permille::new);
    checked
        .map(Some)
        .ok_or_else(|| JsonProblem::new(&path, "expected a whole number from 0 to 1000"))
}

/// The problem of a `kind` that is none of `known`.
#[must_use]
pub fn unknown_kind(path: &str, known: &[&str]) -> JsonProblem {
    let problem = format!("unknown kind; expected one of: {}", known.join(", "));
    JsonProblem::new(&format!("{path}.kind"), &problem)
}

/// The problem of a name that is none of `known`.
#[must_use]
pub fn unknown_name(path: &str, known: &[&str]) -> JsonProblem {
    let problem = format!("expected one of: {}", known.join(", "));
    JsonProblem::new(path, &problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_spans_and_places_read_back_as_written() {
        for source in [Source::Part(PartNo(3)), Source::Amendment(AmendmentNo(1))] {
            let span = Span {
                source,
                words: WordRange { start: 1, end: 4 },
            };
            assert_eq!(read_span(&span_json(&span), "span"), Ok(span));
        }
        let places = [
            Place::NotPlaced,
            Place::Instruction,
            Place::Field {
                field: FieldId("notes".to_owned()),
                row: 2,
            },
        ];
        for place in places {
            assert_eq!(read_place(&place_json(&place), "place"), Ok(place));
        }
    }

    #[test]
    fn replies_and_certainties_read_back_as_written() {
        let replies = [
            Reply::Choose(1),
            Reply::Typed(Spoken::new("the left side".to_owned())),
            Reply::Dismiss,
        ];
        for reply in replies {
            assert_eq!(read_reply(&reply_json(&reply), "reply"), Ok(reply));
        }
        for certainty in [Certainty::Certain, Certainty::ToConfirm] {
            let written = certainty_json(certainty);
            assert_eq!(read_certainty(&written, "certainty"), Ok(certainty));
        }
    }

    #[test]
    fn rules_and_forms_read_back_as_written() {
        for rule in [
            Rule::Number,
            Rule::Unit,
            Rule::NewLine,
            Rule::NewParagraph,
            Rule::FullStop,
        ] {
            assert_eq!(read_rule(&rule_json(rule), "rule"), Ok(rule));
            let form = ProposedForm {
                item: 1,
                rule,
                span: Span {
                    source: Source::Part(PartNo(0)),
                    words: WordRange { start: 2, end: 3 },
                },
            };
            assert_eq!(
                read_proposed_form(&proposed_form_json(&form), "form"),
                Ok(form)
            );
        }
        let id = WishId {
            epoch: Epoch(2),
            number: 17,
        };
        assert_eq!(read_wish_id(&wish_id_json(id), "wish"), Ok(id));
    }

    #[test]
    fn a_focus_reads_back_as_written() {
        let focus = Focus {
            field: Some(FieldId("amount".to_owned())),
            row: 1,
            only: true,
        };
        let written = focus_json(&focus);
        let object = Object::open(&written, "focus", &["field", "row", "only"]).unwrap();
        assert_eq!(read_focus(&object), Ok(focus));
    }

    #[test]
    fn a_wrong_value_names_its_path() {
        let wrong = json!({ "source": { "kind": "part", "part": -1 }, "words": {} });
        let problem = read_span(&wrong, "span").unwrap_err();
        assert_eq!(problem.path, "span.source.part");
        let misspelt = json!({ "kind": "choose", "opton": 1 });
        let problem = read_reply(&misspelt, "reply").unwrap_err();
        assert!(
            problem.problem.contains("unknown key \"opton\""),
            "{problem}"
        );
        let unknown = json!({ "kind": "maybe" });
        assert_eq!(
            read_reply(&unknown, "reply").unwrap_err().path,
            "reply.kind"
        );
    }
}
