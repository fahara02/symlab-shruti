//! Printing for people: results on stdout, problems on stderr, through locked handles.

use std::io::{self, Write};

/// Prints one line of results on stdout.
pub fn say(text: &str) {
    // A closed stdout cannot be reported anywhere; the exit code still tells the result.
    let _unreported = writeln!(io::stdout().lock(), "{text}");
}

/// Prints one line about a problem on stderr.
pub fn complain(text: &str) {
    // A closed stderr cannot be reported anywhere; the exit code still tells the result.
    let _unreported = writeln!(io::stderr().lock(), "{text}");
}
