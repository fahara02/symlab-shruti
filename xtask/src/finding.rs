//! One broken rule at one place, and the report of all comments of a rule.

use crate::output;

/// One place in the sources that breaks a rule of the code standard.
pub struct Comment {
    /// Where: `file:line`, `file`, or empty when the comment is about no single place.
    place: String,
    /// What is wrong there.
    message: String,
}

impl Comment {
    /// A comment at one line of a file.
    pub fn at_line(file: &str, line: usize, message: String) -> Self {
        Self {
            place: format!("{file}:{line}"),
            message,
        }
    }

    /// A comment about a whole file.
    pub fn in_file(file: &str, message: String) -> Self {
        Self {
            place: file.to_owned(),
            message,
        }
    }

    /// A comment about no single place.
    pub fn general(message: String) -> Self {
        Self {
            place: String::new(),
            message,
        }
    }

    /// The comment as one line of a report.
    fn describe(&self) -> String {
        if self.place.is_empty() {
            self.message.clone()
        } else {
            format!("{}: {}", self.place, self.message)
        }
    }
}

/// Prints every comment of a rule under its title; true when there are none.
pub fn report(rule: &str, comments: &[Comment]) -> bool {
    if comments.is_empty() {
        output::say(&format!("ok    {rule}"));
        return true;
    }
    output::complain(&format!("FAIL  {rule}: {} comment(s)", comments.len()));
    for comment in comments {
        output::complain(&format!("      {}", comment.describe()));
    }
    false
}
