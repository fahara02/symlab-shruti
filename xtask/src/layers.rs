//! Rule: the layers of shruti-core use only themselves and the layers below them.
//!
//! The top-level module folders of `crates/shruti-core/src`, lowest first, are the layers:
//! base, encoding, model, sound, recognition, placement, dictation. A file in one layer may
//! name `crate::<layer>` only for its own layer or a lower one. Paths are read from every line
//! that is not a comment, both `crate::x` and `crate::{x, y}`. `lib.rs` is the table of
//! contents and is exempt; any other file outside the layer folders is a comment.

use std::path::Path;

use crate::comment::Comment;
use crate::source_files::{
    SourceFile, brace_depth_after, leading_identifier, line_number_at, starts_word,
    without_comment_lines,
};

/// The source folder of the layered crate, from the workspace folder.
const CORE_SOURCE: &str = "crates/shruti-core/src";
/// The layers, lowest first.
const LAYERS: [&str; 7] = [
    "base",
    "encoding",
    "model",
    "sound",
    "recognition",
    "placement",
    "dictation",
];
/// What a path into the crate starts with.
const CRATE_MARK: &str = "crate::";
/// The message for a file that is in no layer.
const OUTSIDE: &str = "file is in no layer folder; put it in the layer it belongs to";
/// The title of this rule in reports.
pub const RULE: &str = "layers: shruti-core uses only its own and lower layers";

/// One path into the crate: its first part, and the line it is on.
struct CratePath {
    /// The part right after `crate::`.
    head: String,
    /// The line of `crate::`.
    line: usize,
}

/// Every use of a higher or unknown layer in shruti-core.
pub fn comments(library: &[SourceFile]) -> Vec<Comment> {
    library.iter().flat_map(layer_breaks).collect()
}

/// The uses of a higher or unknown layer in one file; none for files of other crates.
fn layer_breaks(file: &SourceFile) -> Vec<Comment> {
    let Ok(inside) = file.relative.strip_prefix(CORE_SOURCE) else {
        return Vec::new();
    };
    if inside == Path::new("lib.rs") {
        return Vec::new();
    }
    let Some(own) = layer_of(inside) else {
        return vec![Comment::in_file(&file.shown, OUTSIDE.to_owned())];
    };
    let code = without_comment_lines(&file.text);
    crate_paths(&code)
        .into_iter()
        .filter(|path| layer_rank(&path.head).is_none_or(|rank| rank > own))
        .map(|path| break_comment(file, own, &path))
        .collect()
}

/// The comment for a path that reaches above layer `own`.
fn break_comment(file: &SourceFile, own: usize, path: &CratePath) -> Comment {
    let layer = LAYERS.get(own).copied().unwrap_or_default();
    let message = format!(
        "`crate::{}` is not layer `{layer}` or a layer below it",
        path.head
    );
    Comment::at_line(&file.shown, path.line, message)
}

/// The layer of a file, by its first folder below the source folder (or its own stem).
fn layer_of(inside: &Path) -> Option<usize> {
    let first = inside.components().next()?.as_os_str().to_string_lossy();
    layer_rank(first.strip_suffix(".rs").unwrap_or(first.as_ref()))
}

/// The place of a layer in the order, lowest first; none for a name that is no layer.
fn layer_rank(name: &str) -> Option<usize> {
    LAYERS.iter().position(|layer| *layer == name)
}

/// Every `crate::` path of `code`, one for each name of a `crate::{...}` group.
fn crate_paths(code: &str) -> Vec<CratePath> {
    code.match_indices(CRATE_MARK)
        .filter(|(position, _)| starts_word(code, *position))
        .flat_map(|(position, _)| {
            let line = line_number_at(code, position);
            let start = position.saturating_add(CRATE_MARK.len());
            let rest = code.get(start..).unwrap_or_default();
            heads(rest)
                .into_iter()
                .map(move |head| CratePath { head, line })
        })
        .collect()
}

/// The first parts of the paths that `rest` (the text after `crate::`) starts with.
fn heads(rest: &str) -> Vec<String> {
    match rest.strip_prefix('{') {
        Some(group) => flatten_group(group)
            .split(',')
            .map(|item| leading_identifier(item.trim_start()).to_owned())
            .filter(|head| !head.is_empty())
            .collect(),
        None => vec![leading_identifier(rest).to_owned()],
    }
}

/// The text of a `{...}` group (given without its `{`) up to its closing brace, with the
/// groups nested inside it left out, so only its own commas remain.
fn flatten_group(group: &str) -> String {
    let mut depth: usize = 0;
    let mut kept = String::new();
    for character in group.chars() {
        if character == '}' && depth == 0 {
            break;
        }
        depth = brace_depth_after(depth, character);
        if depth == 0 && character != '}' {
            kept.push(character);
        }
    }
    kept
}
