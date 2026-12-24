//! Rule: no line is wider than 100 characters, in every Rust file of `crates/` and `xtask/`.

use crate::comment::Comment;
use crate::source_files::SourceFile;

/// The widest line allowed, in characters.
const MAX_WIDTH: usize = 100;
/// The title of this rule in reports.
pub const RULE: &str = "line width: at most 100 characters";

/// Every line wider than the limit.
pub fn comments(files: &[&SourceFile]) -> Vec<Comment> {
    files.iter().copied().flat_map(wide_lines).collect()
}

/// The lines of one file wider than the limit.
fn wide_lines(file: &SourceFile) -> Vec<Comment> {
    file.text
        .lines()
        .enumerate()
        .map(|(index, line)| (index, line.chars().count()))
        .filter(|(_, width)| *width > MAX_WIDTH)
        .map(|(index, width)| {
            let message = format!("line is {width} characters wide; at most {MAX_WIDTH}");
            Comment::at_line(&file.shown, index.saturating_add(1), message)
        })
        .collect()
}
