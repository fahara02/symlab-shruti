//! Rule: no module is named after a vague idea (utils, helpers, common, manager), neither as a
//! file nor in a `mod` declaration. A module is named after what it does.

use std::path::Path;

use crate::breach::Breach;
use crate::source_files::{SourceFile, is_comment_line, leading_identifier};

/// Names that say nothing about what a module does.
const BANNED: [&str; 4] = ["utils", "helpers", "common", "manager"];
/// What every breach of this rule advises.
const ADVICE: &str = "name the module after what it does";
/// The title of this rule in reports.
pub const RULE: &str = "names: no module called utils, helpers, common or manager";

/// Every file and every `mod` declaration with a banned name.
pub fn breaches(files: &[&SourceFile]) -> Vec<Breach> {
    let mut breaches: Vec<Breach> = files.iter().copied().filter_map(banned_file).collect();
    breaches.extend(files.iter().copied().flat_map(banned_declarations));
    breaches
}

/// A breach when the module that `file` stands for has a banned name.
fn banned_file(file: &SourceFile) -> Option<Breach> {
    let name = module_name(&file.relative)?;
    if !is_banned(&name) {
        return None;
    }
    Some(Breach::in_file(
        &file.shown,
        format!("module `{name}`: {ADVICE}"),
    ))
}

/// The module a file stands for: its stem, or the name of its folder for `mod.rs`.
fn module_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    if stem != "mod" {
        return Some(stem.into_owned());
    }
    let folder = path.parent()?.file_name()?;
    Some(folder.to_string_lossy().into_owned())
}

/// Every `mod` declaration of `file` with a banned name.
fn banned_declarations(file: &SourceFile) -> Vec<Breach> {
    file.text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| Some((index, declared_module(line)?)))
        .filter(|(_, name)| is_banned(name))
        .map(|(index, name)| {
            let message = format!("`mod {name}`: {ADVICE}");
            Breach::at_line(&file.shown, index.saturating_add(1), message)
        })
        .collect()
}

/// The name a line declares when it is a `mod` declaration (`mod x;`, `pub(crate) mod x {`).
fn declared_module(line: &str) -> Option<&str> {
    if is_comment_line(line) {
        return None;
    }
    let mut words = line
        .split_whitespace()
        .skip_while(|word| word.starts_with("pub"));
    if words.next()? != "mod" {
        return None;
    }
    let name = leading_identifier(words.next()?);
    if name.is_empty() {
        return None;
    }
    Some(name)
}

/// True for a banned module name.
fn is_banned(name: &str) -> bool {
    BANNED.contains(&name)
}
