//! The binary's log: one line per event on the error output, `shruti-server: <event> key=value`.
//! Never text, sound, tokens, principals or paths: only what happened and counts.

use std::fmt::Display;
use std::io::Write as _;

/// Writes one line. A log that cannot be written is dropped: the server goes on.
pub fn line(event: &str, fields: &[(&str, &dyn Display)]) {
    let mut text = text(event, fields);
    text.push('\n');
    let _dropped_if_unwritable = std::io::stderr().lock().write_all(text.as_bytes());
}

/// The text of one line, without its end.
#[must_use]
pub fn text(event: &str, fields: &[(&str, &dyn Display)]) -> String {
    let mut text = format!("shruti-server: {event}");
    for (key, value) in fields {
        text.push_str(&format!(" {key}={value}"));
    }
    text
}
