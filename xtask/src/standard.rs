//! Group 4 of `check`: the rules read from the source files themselves. Every rule runs and
//! reports all its breaches; the group fails when any rule has one.

use std::path::Path;

use crate::breach::report;
use crate::source_files::Sources;
use crate::{deviations, layers, names, output, proto_copy, recursion, size, trace, width};

/// Runs every source rule; true when none has a breach.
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
        report(size::RULE, &size::breaches(library)),
        report(width::RULE, &width::breaches(&every_file)),
        report(names::RULE, &names::breaches(&every_file)),
        report(layers::RULE, &layers::breaches(library)),
        report(recursion::RULE, &recursion::breaches(library)),
        report(
            deviations::RULE,
            &deviations::breaches(root, (library, &sources.tests)),
        ),
        report(trace::RULE, &trace::check(root, &sources)),
        report(proto_copy::RULE, &proto_copy::breaches(root)),
    ];
    passed.iter().all(|rule_passed| *rule_passed)
}
