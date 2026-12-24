//! Rule: every lint exception in library code names an approved deviation.
//!
//! Each `#[allow(`, `#![allow(`, `#[expect(` or `#![expect(` in `crates/*/src` before the unit
//! tests carries a `DEV-nnn` tag on the same line or the line before it. Every tag used there
//! is listed in docs/deviations.md, and every deviation listed there is used.

use std::fs;
use std::path::Path;

use crate::comment::Comment;
use crate::ids::deviation_ids;
use crate::source_files::{SourceFile, is_comment_line, production_part};

/// Where the deviations are listed, from the workspace folder.
const LIST_PATH: &str = "docs/deviations.md";
/// What starts a lint exception.
const EXCEPTION_MARKS: [&str; 4] = ["#[allow(", "#![allow(", "#[expect(", "#![expect("];
/// The title of this rule in reports.
pub const RULE: &str = "deviations: every lint exception is a listed, used deviation";

/// One deviation tag in the code.
struct Tag {
    /// The deviation id, such as `DEV-001`.
    id: String,
    /// The file of the tag, for messages.
    file: String,
    /// The line of the tag.
    line: usize,
}

/// Untagged exceptions, tags that are not listed, and listed deviations that are not used. A tag
/// counts as used in library code and in integration tests alike; only library code must tag
/// its exceptions.
pub fn comments(root: &Path, (library, tests): (&[SourceFile], &[SourceFile])) -> Vec<Comment> {
    let Ok(list_text) = fs::read_to_string(root.join(LIST_PATH)) else {
        return vec![Comment::general(format!("{LIST_PATH} missing"))];
    };
    let listed = listed_ids(&list_text);
    let used: Vec<Tag> = library.iter().chain(tests).flat_map(tags_in).collect();
    let mut comments: Vec<Comment> = library.iter().flat_map(untagged_exceptions).collect();
    comments.extend(unlisted_tags(&used, &listed));
    comments.extend(unused_deviations(&used, &listed));
    comments
}

/// True when line `index` (counted from 0) of `lines`, or the line before it, carries a tag.
pub fn has_tag_near(lines: &[&str], index: usize) -> bool {
    let previous = index.checked_sub(1).and_then(|before| lines.get(before));
    [lines.get(index), previous]
        .into_iter()
        .flatten()
        .any(|line| !deviation_ids(line).is_empty())
}

/// The ids in the first column of the table rows of the deviation list, each once.
fn listed_ids(list_text: &str) -> Vec<String> {
    let mut ids: Vec<String> = list_text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('|'))
        .filter_map(|row| row.split('|').next())
        .flat_map(deviation_ids)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// The lint exceptions of one file that carry no tag.
fn untagged_exceptions(file: &SourceFile) -> Vec<Comment> {
    let lines: Vec<&str> = production_part(&file.text).lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(index, line)| is_exception(line) && !has_tag_near(&lines, *index))
        .map(|(index, _)| {
            let message = "lint exception without a DEV-nnn tag on this or the line before";
            Comment::at_line(&file.shown, index.saturating_add(1), message.to_owned())
        })
        .collect()
}

/// True for a code line that starts a lint exception.
fn is_exception(line: &str) -> bool {
    !is_comment_line(line) && EXCEPTION_MARKS.iter().any(|mark| line.contains(mark))
}

/// Every deviation tag in the code of one file, comments included.
fn tags_in(file: &SourceFile) -> Vec<Tag> {
    production_part(&file.text)
        .lines()
        .enumerate()
        .flat_map(|(index, line)| {
            deviation_ids(line).into_iter().map(move |id| Tag {
                id,
                file: file.shown.clone(),
                line: index.saturating_add(1),
            })
        })
        .collect()
}

/// The tags whose id is not in the list.
fn unlisted_tags(used: &[Tag], listed: &[String]) -> Vec<Comment> {
    used.iter()
        .filter(|tag| !listed.contains(&tag.id))
        .map(|tag| {
            let message = format!("{} is not listed in {LIST_PATH}", tag.id);
            Comment::at_line(&tag.file, tag.line, message)
        })
        .collect()
}

/// The listed deviations that no tag uses.
fn unused_deviations(used: &[Tag], listed: &[String]) -> Vec<Comment> {
    listed
        .iter()
        .filter(|id| !used.iter().any(|tag| tag.id.as_str() == id.as_str()))
        .map(|id| Comment::in_file(LIST_PATH, format!("{id} is used nowhere; remove it")))
        .collect()
}
