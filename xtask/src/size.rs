//! Rule: a library source file (`crates/*/src`) holds at most 450 lines of code before its
//! unit tests. Blank lines and lines that are only a comment are not counted; everything from
//! a `#[cfg(test)]` line at column 0 on is not counted.

use crate::comment::Comment;
use crate::source_files::{SourceFile, is_comment_line, production_part};

/// The most lines of code a library file may hold.
const MAX_CODE_LINES: usize = 450;
/// The title of this rule in reports.
pub const RULE: &str = "file size: at most 450 lines of code before the unit tests";

/// Every library file with too many lines of code.
pub fn comments(library: &[SourceFile]) -> Vec<Comment> {
    library.iter().filter_map(oversized).collect()
}

/// A comment when `file` holds too many lines of code.
fn oversized(file: &SourceFile) -> Option<Comment> {
    let code_lines = code_line_count(production_part(&file.text));
    if code_lines <= MAX_CODE_LINES {
        return None;
    }
    let message = format!("{code_lines} lines of code; at most {MAX_CODE_LINES}");
    Some(Comment::in_file(&file.shown, message))
}

/// The lines of `text` that are neither blank nor only a comment.
fn code_line_count(text: &str) -> usize {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !is_comment_line(line))
        .count()
}
