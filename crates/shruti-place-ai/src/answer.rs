//! Reading a model's answer. The answer must be one JSON object that keeps the schema of the
//! question to the letter: every described field a key and no other, each a list of
//! `{from, to, text, row, unsure}` with no other key, the numbers whole and from 1, rows as the
//! layout allows. Anything else is a broken answer, refused as a whole: nothing of it is placed.
//! Whether the numbers name free heard words, and whether the text is those words, is checked
//! value by value afterwards (`crate::choose`).

use std::fmt;

use serde_json::{Map, Value as Json};
use shruti_core::{FieldId, FieldShape, Layout};
use shruti_place::Description;

use crate::failure::AiFailure;

/// The keys of one value, in the schema's order.
pub(crate) const VALUE_KEYS: [&str; 5] = ["from", "to", "text", "row", "unsure"];

/// One value of an answer: the heard words it takes, by their numbers in the question, where
/// they go, and how sure the model is.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    /// The field.
    pub(crate) field: FieldId,
    /// The row: 0 for a field without rows, from 1 for a field in rows.
    pub(crate) row: u32,
    /// The number of the first word taken, from 1.
    pub(crate) from: u64,
    /// The number of the last word taken, included.
    pub(crate) to: u64,
    /// The words as the model copied them: a check against the numbers, never placed.
    pub(crate) text: String,
    /// The model was unsure.
    pub(crate) unsure: bool,
}

impl fmt::Debug for Choice {
    /// Everything but the text, which holds heard words.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Choice")
            .field("field", &self.field)
            .field("row", &self.row)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("unsure", &self.unsure)
            .finish_non_exhaustive()
    }
}

/// The values of an answer, field by field in page order, each field's values in the order the
/// model gave them.
///
/// # Errors
///
/// [`AiFailure::Broken`] when the text is not the JSON the schema asks for, or holds more than
/// `values_max` values.
pub(crate) fn choices(
    text: &str,
    description: &Description,
    layout: &Layout,
    values_max: usize,
) -> Result<Vec<Choice>, AiFailure> {
    let answer: Json = serde_json::from_str(text.trim()).map_err(|_| AiFailure::Broken)?;
    let object = answer.as_object().ok_or(AiFailure::Broken)?;
    let described = description.fields();
    let known = |key: &String| described.iter().any(|field| field.id.0 == *key);
    if object.len() != described.len() || !object.keys().all(known) {
        return Err(AiFailure::Broken);
    }
    let mut choices = Vec::new();
    for field in described {
        let list = object
            .get(&field.id.0)
            .and_then(Json::as_array)
            .ok_or(AiFailure::Broken)?;
        let shape = layout.shape(&field.id).ok_or(AiFailure::Broken)?;
        for item in list {
            choices.push(choice_of(item, &field.id, shape)?);
            if choices.len() > values_max {
                return Err(AiFailure::Broken);
            }
        }
    }
    Ok(choices)
}

/// One value, checked against the schema and the field's shape.
fn choice_of(item: &Json, field: &FieldId, shape: FieldShape) -> Result<Choice, AiFailure> {
    let object: &Map<String, Json> = item.as_object().ok_or(AiFailure::Broken)?;
    let exact =
        object.len() == VALUE_KEYS.len() && VALUE_KEYS.iter().all(|key| object.contains_key(*key));
    if !exact {
        return Err(AiFailure::Broken);
    }
    let text = object
        .get("text")
        .and_then(Json::as_str)
        .ok_or(AiFailure::Broken)?;
    let row = u32::try_from(number(object, "row")?).map_err(|_| AiFailure::Broken)?;
    let unsure = object
        .get("unsure")
        .and_then(Json::as_bool)
        .ok_or(AiFailure::Broken)?;
    let row_fits = match shape {
        FieldShape::Plain => row == 0,
        FieldShape::InRows => row >= 1,
        FieldShape::Group => false,
    };
    if !row_fits {
        return Err(AiFailure::Broken);
    }
    Ok(Choice {
        field: field.clone(),
        row,
        from: number(object, "from")?,
        to: number(object, "to")?,
        text: text.to_owned(),
        unsure,
    })
}

/// A whole number, not negative, under `key`.
fn number(object: &Map<String, Json>, key: &str) -> Result<u64, AiFailure> {
    object
        .get(key)
        .and_then(Json::as_u64)
        .ok_or(AiFailure::Broken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::{FieldDraft, LanguageDraft, LayoutDraft, RecogniserDraft, Script};
    use shruti_core::{Settings, SettingsDraft};
    use shruti_place::{DescriptionDraft, FieldDescription};

    fn settings() -> Settings {
        let mut group = FieldDraft::plain("sizes");
        group.fields.push(FieldDraft::plain("size"));
        let draft = SettingsDraft {
            language: "en".to_owned(),
            languages: vec![LanguageDraft::new("en", &[Script::Latin])],
            recognisers: vec![RecogniserDraft::new("cloud")],
            layout: LayoutDraft {
                fields: vec![FieldDraft::plain("notes"), group],
            },
            ..SettingsDraft::default()
        };
        Settings::check(&draft).unwrap()
    }

    fn description(settings: &Settings) -> Description {
        let field = |id: &str| FieldDescription {
            id: id.to_owned(),
            title: id.to_owned(),
            ..FieldDescription::default()
        };
        let draft = DescriptionDraft {
            fields: vec![field("notes"), field("size")],
        };
        Description::check(&draft, settings).unwrap()
    }

    fn read(text: &str) -> Result<Vec<Choice>, AiFailure> {
        let settings = settings();
        choices(text, &description(&settings), settings.layout(), 8)
    }

    // covers: REQ-AIPLACE-001
    #[test]
    fn a_good_answer_gives_its_values_in_page_order() {
        let text = r#"{"size":[{"from":3,"to":3,"text":"two","row":1,"unsure":false}],
                 "notes":[{"from":1,"to":2,"text":"all fine","row":0,"unsure":true}]}"#;
        let choices = read(text).unwrap();
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].field.0, "notes");
        assert_eq!((choices[0].from, choices[0].to), (1, 2));
        assert!(choices[0].unsure);
        assert_eq!((choices[1].field.0.as_str(), choices[1].row), ("size", 1));
        assert!(!format!("{choices:?}").contains("fine"));
    }

    // covers: REQ-AIPLACE-005
    #[test]
    fn answers_that_break_the_schema_are_broken() {
        let broken = [
            "not json",
            "[1, 2]",
            "```json\n{}\n```",
            r#"{"notes":[]}"#,
            r#"{"notes":[],"size":[],"other":[]}"#,
            r#"{"notes":[{"text":"a","row":0,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1,"text":"a","row":0}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1,"text":"a","row":0,"unsure":false,"x":1}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1,"text":3,"row":0,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":-1,"to":1,"text":"a","row":0,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1.5,"text":"a","row":0,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":"1","to":1,"text":"a","row":0,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1,"text":"a","row":-1,"unsure":false}],"size":[]}"#,
            r#"{"notes":[{"from":1,"to":1,"text":"a","row":2,"unsure":false}],"size":[]}"#,
            r#"{"notes":[],"size":[{"from":1,"to":1,"text":"a","row":0,"unsure":false}]}"#,
            r#"{"notes":{"text":"a"},"size":[]}"#,
        ];
        for text in broken {
            assert_eq!(read(text), Err(AiFailure::Broken), "{text}");
        }
    }

    // covers: REQ-AIPLACE-005
    #[test]
    fn too_many_values_are_broken() {
        let one = r#"{"from":1,"to":1,"text":"a","row":0,"unsure":false}"#;
        let many = [one; 9].join(",");
        let text = format!(r#"{{"notes":[{many}],"size":[]}}"#);
        assert_eq!(read(&text), Err(AiFailure::Broken));
    }
}
