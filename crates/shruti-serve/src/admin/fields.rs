//! The fields of the admin listener's request bodies, checked, and the parts of a dictation's
//! owner it shows.

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};

use super::answer;
use crate::hooks;

/// The fields of an open: profile (required), onBehalfOf, tenant and label (optional); every
/// problem at once.
pub(super) type OpenFields = (String, Option<String>, Option<String>, Option<String>);

pub(super) fn open_fields(object: &serde_json::Map<String, Value>) -> Result<OpenFields, Response> {
    let profile = optional_name(object, "profile")
        .and_then(|found| found.ok_or_else(|| field_problem("profile", "required")));
    let person = optional_name(object, "onBehalfOf");
    let tenant = optional_name(object, "tenant");
    let label = optional_name(object, "label");
    let problems: Vec<Value> = [
        profile.as_ref().err(),
        person.as_ref().err(),
        tenant.as_ref().err(),
        label.as_ref().err(),
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect();
    match (profile, person, tenant, label) {
        (Ok(profile), Ok(person), Ok(tenant), Ok(label)) => Ok((profile, person, tenant, label)),
        _ => Err(answer(
            StatusCode::BAD_REQUEST,
            &json!({ "problems": problems }),
        )),
    }
}

/// A field's problem, as one entry of a `problems` list.
fn field_problem(key: &str, problem: &str) -> Value {
    json!({ "path": key, "problem": problem })
}

/// An optional host name field: 1 to 128 characters, no control character.
fn optional_name(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, Value> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text))
            if !text.is_empty()
                && text.chars().count() <= hooks::NAME_CHARS_MAX
                && !text.chars().any(char::is_control) =>
        {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(field_problem(key, "expected 1 to 128 characters")),
    }
}

/// The owner's parts: (tenant, principal, person), from the name the hub counts limits against.
pub(super) fn owner_parts(owner: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    let Some(owner) = owner else {
        return (None, None, None);
    };
    let (principal, person) = match owner.split_once('\u{0}') {
        Some((principal, person)) => (principal, Some(person.to_owned())),
        None => (owner, None),
    };
    let (principal, tenant) = hooks::split(principal);
    (
        tenant.map(str::to_owned),
        Some(principal.to_owned()),
        person,
    )
}
