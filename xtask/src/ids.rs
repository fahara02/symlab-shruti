//! Comment numbered ids in text: requirements such as `REQ-ABC-001` and deviations such as
//! `DEV-001`. Each id is a whole word: no letter, digit or `_` right before or after it.

use crate::source_files::{leading_identifier, starts_word};

/// Every requirement id (`REQ-`, capital letters, `-`, three digits) in `text`, in order.
pub fn requirement_ids(text: &str) -> Vec<String> {
    ids_in(text, "REQ-", read_requirement_id)
}

/// Every deviation id (`DEV-`, three digits) in `text`, in order.
pub fn deviation_ids(text: &str) -> Vec<String> {
    ids_in(text, "DEV-", read_deviation_id)
}

/// Every id that `read` finds where `prefix` starts a word of `text`.
fn ids_in(text: &str, prefix: &str, read: fn(&str) -> Option<String>) -> Vec<String> {
    text.match_indices(prefix)
        .filter(|(position, _)| starts_word(text, *position))
        .filter_map(|(position, _)| text.get(position..))
        .filter_map(read)
        .collect()
}

/// The requirement id at the start of `text`, if there is one.
fn read_requirement_id(text: &str) -> Option<String> {
    let after_prefix = text.strip_prefix("REQ-")?;
    let area_length = after_prefix
        .find(|character: char| !character.is_ascii_uppercase())
        .unwrap_or(after_prefix.len());
    if area_length == 0 {
        return None;
    }
    let area = after_prefix.get(..area_length)?;
    let number = three_digits(after_prefix.get(area_length..)?.strip_prefix('-')?)?;
    Some(format!("REQ-{area}-{number}"))
}

/// The deviation id at the start of `text`, if there is one.
fn read_deviation_id(text: &str) -> Option<String> {
    let number = three_digits(text.strip_prefix("DEV-")?)?;
    Some(format!("DEV-{number}"))
}

/// The three digits that make up the whole first word of `text`, if they do.
fn three_digits(text: &str) -> Option<&str> {
    let word = leading_identifier(text);
    let is_number = word.len() == 3 && word.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then_some(word)
}
