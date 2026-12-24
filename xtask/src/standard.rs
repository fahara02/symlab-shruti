//! Group 4 of `check`: the rules read from the source files themselves. Every rule runs and
//! reports all its comments; the group fails when any rule has one.

use std::path::Path;

use crate::comment::report;
use crate::source_files::Sources;
use crate::{deviations, layers, names, output, recursion, size, trace, width};

/// Runs every source rule; true when none has a comment.
pub fn check(root: &Path) -> bool {
    output::say("== own source checks");
    let sources = match Sources::load(root) {
        Ok(sources) => sources,
        Err(error) => {
            output::complain(&format!("FAIL  cannot read the sources: {error}"));
            return false;
        }
    };
    let every_file = sources.all();
    let library = &sources.library;
    let passed = [
        report(size::RULE, &size::comments(library)),
        report(width::RULE, &width::comments(&every_file)),
        report(names::RULE, &names::comments(&every_file)),
        report(layers::RULE, &layers::comments(library)),
        report(recursion::RULE, &recursion::comments(library)),
        report(
            deviations::RULE,
            &deviations::comments(root, (library, &sources.tests)),
        ),
        report(trace::RULE, &trace::check(root, &sources)),
    ];
    passed.iter().all(|rule_passed| *rule_passed)
}
