//! Rule: every requirement is covered by a test, and tests cover only listed requirements.
//!
//! Requirements are the ids such as `REQ-ABC-001` in docs/requirements.md. A test says what it
//! covers in a comment above it: `// covers: REQ-ABC-001, REQ-ABC-002`; the test is the first
//! function after the comment. Tests are the files under `crates/*/tests` and the unit tests
//! (from `#[cfg(test)]` on) of the files under `crates/*/src`.

use std::fs;
use std::path::Path;

use crate::breach::{self, Breach};
use crate::ids::requirement_ids;
use crate::output;
use crate::source_files::{
    SourceFile, Sources, leading_identifier, line_number_at, starts_word, test_start,
};

/// Where the requirements are listed, from the workspace folder.
const LIST_PATH: &str = "docs/requirements.md";
/// What a coverage comment says before its ids.
const COVERS_MARK: &str = "covers:";
/// The title of this rule in reports.
pub const RULE: &str = "requirements: each one covered, tests cover only listed ones";

/// One `covers:` comment and the test function after it.
struct Coverage {
    /// The requirement ids the comment names.
    ids: Vec<String>,
    /// The file of the comment, for messages.
    file: String,
    /// The line of the comment.
    line: usize,
    /// The name of the test function after the comment, or `?` when none follows.
    test: String,
}

/// The listed requirements and every coverage comment of the tests.
struct Trace {
    /// The requirement ids of the list, sorted, each once.
    requirements: Vec<String>,
    /// Every coverage comment of the tests.
    coverage: Vec<Coverage>,
    /// Ids that start more than one row of the list: each must be defined once.
    defined_twice: Vec<String>,
}

/// `cargo xtask trace`: prints the trace table and this rule's breaches; true when none.
pub fn print(root: &Path) -> bool {
    let sources = match Sources::load(root) {
        Ok(sources) => sources,
        Err(error) => {
            output::complain(&format!("FAIL  cannot read the sources: {error}"));
            return false;
        }
    };
    match load(root, &sources) {
        Ok(trace) => {
            for row in table(&trace) {
                output::say(&row);
            }
            breach::report(RULE, &breaches(&trace))
        }
        Err(missing) => breach::report(RULE, &[missing]),
    }
}

/// The breaches of this rule, for `cargo xtask check`.
pub fn check(root: &Path, sources: &Sources) -> Vec<Breach> {
    match load(root, sources) {
        Ok(trace) => breaches(&trace),
        Err(missing) => vec![missing],
    }
}

/// Reads the requirement list and the coverage comments of every test.
fn load(root: &Path, sources: &Sources) -> Result<Trace, Breach> {
    let list_text = fs::read_to_string(root.join(LIST_PATH))
        .map_err(|_| Breach::general(format!("{LIST_PATH} missing")))?;
    let defined_twice = defined_twice(&list_text);
    let mut requirements = requirement_ids(&list_text);
    requirements.sort();
    requirements.dedup();
    let unit = sources
        .library
        .iter()
        .flat_map(|file| coverage_in(file, test_start(&file.text)));
    let documented = sources.library.iter().flat_map(doc_test_coverage);
    let integration = sources.tests.iter().flat_map(|file| coverage_in(file, 0));
    let scripts = script_tests(root);
    let scripted = scripts.iter().flat_map(|file| coverage_in(file, 0));
    Ok(Trace {
        requirements,
        coverage: unit
            .chain(integration)
            .chain(documented)
            .chain(scripted)
            .collect(),
        defined_twice,
    })
}

/// The ids that start more than one row (`| REQ-ABC-001 |`) of the requirement list.
fn defined_twice(list_text: &str) -> Vec<String> {
    let mut defined: Vec<String> = list_text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('|'))
        .map(str::trim_start)
        .filter(|row| row.starts_with("REQ-"))
        .filter_map(|row| requirement_ids(row).into_iter().next())
        .collect();
    defined.sort();
    let mut twice: Vec<String> = defined
        .windows(2)
        .filter_map(|pair| match pair {
            [first, second] if first == second => Some(first.clone()),
            _ => None,
        })
        .collect();
    twice.dedup();
    twice
}

/// The JavaScript test files of the npm packages and the lab: `npm/*/test/*.js` and
/// `site/test/*.mjs`. Their tests are `test("name", ...)` calls.
fn script_tests(root: &Path) -> Vec<SourceFile> {
    let mut folders: Vec<(std::path::PathBuf, &str)> = vec![(root.join("site/test"), "mjs")];
    let packages = fs::read_dir(root.join("npm"))
        .into_iter()
        .flatten()
        .flatten();
    folders.extend(packages.map(|package| (package.path().join("test"), "js")));
    let mut files: Vec<SourceFile> = folders
        .iter()
        .flat_map(|(folder, extension)| script_files(root, folder, extension))
        .collect();
    files.sort_by(|a, b| a.shown.cmp(&b.shown));
    files
}

/// The files of one folder with one extension, read.
fn script_files(root: &Path, folder: &Path, extension: &str) -> Vec<SourceFile> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|found| found == extension))
        .filter_map(|path| {
            let text = fs::read_to_string(&path).ok()?;
            let relative = path.strip_prefix(root).ok()?.to_path_buf();
            let shown = relative.to_string_lossy().replace('\\', "/");
            Some(SourceFile {
                shown,
                relative,
                text,
            })
        })
        .collect()
}

/// The coverage comments of `file` from byte `start` on.
fn coverage_in(file: &SourceFile, start: usize) -> Vec<Coverage> {
    let first_line = line_number_at(&file.text, start);
    let lines: Vec<&str> = file.text.get(start..).unwrap_or_default().lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| Some((index, covered_ids(line)?)))
        .map(|(index, ids)| Coverage {
            ids,
            file: file.shown.clone(),
            line: first_line.saturating_add(index),
            test: following_test(lines.get(index..).unwrap_or_default()),
        })
        .collect()
}

/// Coverage named in a file's own documentation (`//! covers:`): its doc tests, such as the
/// compile-fail examples of `lib.rs`.
fn doc_test_coverage(file: &SourceFile) -> Vec<Coverage> {
    let end = test_start(&file.text);
    let lines = file.text.get(..end).unwrap_or_default().lines();
    lines
        .enumerate()
        .filter(|(_, line)| line.trim_start().starts_with("//!"))
        .filter_map(|(index, line)| Some((index, covered_ids(line)?)))
        .map(|(index, ids)| Coverage {
            ids,
            file: file.shown.clone(),
            line: index.saturating_add(1),
            test: "doc tests".to_owned(),
        })
        .collect()
}

/// The ids a coverage comment names, when `line` is one.
fn covered_ids(line: &str) -> Option<Vec<String>> {
    let comment = line.trim_start().strip_prefix("//")?;
    let listed = comment
        .trim_start_matches(['/', '!'])
        .trim_start()
        .strip_prefix(COVERS_MARK)?;
    let ids = listed
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    Some(ids)
}

/// The name of the first function after the comment that starts `lines`; `?` when none.
fn following_test(lines: &[&str]) -> String {
    lines
        .iter()
        .skip(1)
        .copied()
        .find_map(function_name)
        .unwrap_or("?")
        .to_owned()
}

/// The name of the function that `line` defines, if it defines one; in a script, the name of
/// the `test("name", ...)` it starts.
fn function_name(line: &str) -> Option<&str> {
    if let Some(rest) = line.trim_start().strip_prefix("test(\"") {
        return rest.split('"').next().filter(|name| !name.is_empty());
    }
    let position = line
        .match_indices("fn ")
        .map(|(position, _)| position)
        .find(|position| starts_word(line, *position))?;
    let name = leading_identifier(line.get(position.saturating_add(3)..)?);
    if name.is_empty() {
        return None;
    }
    Some(name)
}

/// Requirements no test covers, and ids that tests cover but the list does not hold.
fn breaches(trace: &Trace) -> Vec<Breach> {
    let mut breaches: Vec<Breach> = trace
        .requirements
        .iter()
        .filter(|id| covering_tests(trace, id).is_empty())
        .map(|id| Breach::in_file(LIST_PATH, format!("{id} has no covering test")))
        .collect();
    breaches.extend(
        trace
            .defined_twice
            .iter()
            .map(|id| Breach::in_file(LIST_PATH, format!("{id} is defined by more than one row"))),
    );
    let requirements = &trace.requirements;
    breaches.extend(
        trace
            .coverage
            .iter()
            .flat_map(|coverage| unknown_ids(coverage, requirements)),
    );
    breaches
}

/// The breaches for the ids of one comment that are not in the list.
fn unknown_ids(coverage: &Coverage, requirements: &[String]) -> Vec<Breach> {
    coverage
        .ids
        .iter()
        .filter(|id| !requirements.contains(id))
        .map(|id| {
            let test = &coverage.test;
            let message = format!("test `{test}` covers {id}, which {LIST_PATH} does not list");
            Breach::at_line(&coverage.file, coverage.line, message)
        })
        .collect()
}

/// The trace as a markdown table: each requirement and the tests that cover it.
fn table(trace: &Trace) -> Vec<String> {
    let mut rows = vec!["| requirement | tests |".to_owned(), "|---|---|".to_owned()];
    rows.extend(trace.requirements.iter().map(|id| {
        let tests = covering_tests(trace, id);
        let shown = if tests.is_empty() {
            "none".to_owned()
        } else {
            tests.join(", ")
        };
        format!("| {id} | {shown} |")
    }));
    rows
}

/// The tests (`file:function`) that cover requirement `id`.
fn covering_tests(trace: &Trace, id: &str) -> Vec<String> {
    trace
        .coverage
        .iter()
        .filter(|coverage| coverage.ids.iter().any(|covered| covered == id))
        .map(|coverage| format!("{}:{}", coverage.file, coverage.test))
        .collect()
}
