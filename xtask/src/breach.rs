//! One broken rule at one place, and the report of all breaches of a rule.

use crate::output;

/// One place in the sources that breaks a rule of the code standard.
pub struct Breach {
    /// Where: `file:line`, `file`, or empty when the breach is about no single place.
    place: String,
    /// What is wrong there.
    message: String,
}

impl Breach {
    /// A breach at one line of a file.
    pub fn at_line(file: &str, line: usize, message: String) -> Self {
        Self {
            place: format!("{file}:{line}"),
            message,
        }
    }

    /// A breach about a whole file.
    pub fn in_file(file: &str, message: String) -> Self {
        Self {
            place: file.to_owned(),
            message,
        }
    }

    /// A breach about no single place.
    pub fn general(message: String) -> Self {
        Self {
            place: String::new(),
            message,
        }
    }

    /// The breach as one line of a report.
    fn describe(&self) -> String {
        if self.place.is_empty() {
            self.message.clone()
        } else {
            format!("{}: {}", self.place, self.message)
        }
    }
}

/// Prints every breach of a rule under its title; true when there are none.
pub fn report(rule: &str, breaches: &[Breach]) -> bool {
    if breaches.is_empty() {
        output::say(&format!("ok    {rule}"));
        return true;
    }
    output::complain(&format!("FAIL  {rule}: {} breach(s)", breaches.len()));
    for breach in breaches {
        output::complain(&format!("      {}", breach.describe()));
    }
    false
}
