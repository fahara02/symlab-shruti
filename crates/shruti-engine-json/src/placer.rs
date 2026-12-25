//! The rule placer of `shruti-place` for JavaScript. A `place` wish is answered from the
//! dictation's own board and a description of its fields given as JSON:
//! `{ fields: [{ id, title, otherNames, terms }] }`, in the order they stand on the page. The
//! answer is the `placed` answer `shruti_place::RulePlacer` proposes for the same dictation,
//! written as `wish_answer_json` writes it: the same result as the crate, byte for byte.

use serde_json::Value;
use shruti_core::{Dictation, WishAnswer, WishId};
use shruti_json::reader::{JsonProblem, Object};
use shruti_json::shapes::read_wish_id;
use shruti_json::{parse, wish_answer_json};
use shruti_place::{
    Description, DescriptionDraft, DescriptionProblem, FieldDescription, PHRASE_WORDS_MAX,
    RulePlacer,
};

/// The keys of a `place` wish as a step writes it.
const PLACE_WISH_KEYS: [&str; 5] = ["kind", "id", "ownerRevision", "until", "refused"];

/// The `placed` answer of the rule placer to a `place` wish, as JSON text: the wish as a step
/// gave it, the description as JSON text. A wish that is not a `place` wish, or a description
/// that is not one or does not fit the layout, is a problem naming every fault at once.
pub fn rule_answer(
    dictation: &Dictation,
    wish: &str,
    description: &str,
) -> Result<String, JsonProblem> {
    let _wish: WishId = read_place_wish(&parse(wish, "wish")?, "wish")?;
    let draft = read_description(&parse(description, "description")?, "description")?;
    let checked = Description::check(&draft, dictation.settings())
        .map_err(|problems| description_problem(&problems))?;
    let proposal = RulePlacer::new(checked).propose(dictation);
    Ok(wish_answer_json(&WishAnswer::Placed(proposal)).to_string())
}

/// Reads a `place` wish as a step writes it; returns its id.
pub fn read_place_wish(value: &Value, path: &str) -> Result<WishId, JsonProblem> {
    if Object::kind_of(value, path)? != "place" {
        let at = format!("{path}.kind");
        return Err(JsonProblem::new(&at, "expected \"place\": a place wish"));
    }
    let object = Object::open(value, path, &PLACE_WISH_KEYS)?;
    read_wish_id(object.required("id")?, &object.path_of("id"))
}

/// Reads `{ fields: [{ id, title, otherNames, terms }] }`. `fields` left out: no field; `title`
/// left out: no heading; `otherNames` and `terms` left out: none.
pub fn read_description(value: &Value, path: &str) -> Result<DescriptionDraft, JsonProblem> {
    let object = Object::open(value, path, &["fields"])?;
    let fields = object.array("fields")?.into_iter();
    let fields = fields.map(|(field, at)| read_field(field, &at));
    Ok(DescriptionDraft {
        fields: fields.collect::<Result<Vec<FieldDescription>, JsonProblem>>()?,
    })
}

/// Reads one field of a description.
fn read_field(value: &Value, path: &str) -> Result<FieldDescription, JsonProblem> {
    let object = Object::open(value, path, &["id", "title", "otherNames", "terms"])?;
    Ok(FieldDescription {
        id: object.string("id")?,
        title: object.string_or_empty("title")?,
        other_names: object.strings("otherNames")?,
        terms: object.strings("terms")?,
    })
}

/// The problem of a description that does not fit the layout, every fault named.
fn description_problem(problems: &[DescriptionProblem]) -> JsonProblem {
    let messages: Vec<String> = problems.iter().map(description_message).collect();
    let problem = format!("not valid: {}", messages.join("; "));
    JsonProblem::new("description", &problem)
}

/// The message of one fault of a description. `DescriptionProblem` may grow (it is
/// `non_exhaustive`), so a fault this crate does not know yet is named by its debug form.
fn description_message(problem: &DescriptionProblem) -> String {
    if let DescriptionProblem::UnknownField { position } = problem {
        format!("fields[{position}]: not a field of the layout that takes words")
    } else if let DescriptionProblem::Duplicate { position } = problem {
        format!("fields[{position}]: the field is described twice")
    } else if let DescriptionProblem::TooLong { position } = problem {
        format!("fields[{position}]: a heading or term of more than {PHRASE_WORDS_MAX} words")
    } else {
        format!("{problem:?}")
    }
}
