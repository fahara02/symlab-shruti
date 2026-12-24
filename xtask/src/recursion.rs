//! Rule: no recursion in library code.
//!
//! A crude text check of the code before the unit tests, comment lines left out. A function
//! whose body calls itself is reported: a bare `name(`, `Self::name(` or `self.name(`. Calls of
//! the same name on another value (`self.items.len()` inside `fn len`, `inner.encode(out)`) or
//! through another path (`Vec::new(` inside `fn new`) are not counted. Such a call could only
//! recurse through a type that holds itself; the one such type of the core, a layout's field, is
//! walked with a list. A reported function may stay only with a `DEV-nnn` deviation tag on its
//! `fn` line or the line before it.

use crate::deviations::has_tag_near;
use crate::comment::Comment;
use crate::source_files::{
    SourceFile, brace_depth_after, is_identifier_char, leading_identifier, line_number_at,
    production_part, starts_word, without_comment_lines,
};

/// The keyword that starts a function.
const FUNCTION_MARK: &str = "fn ";
/// The title of this rule in reports.
pub const RULE: &str = "recursion: no function calls itself";

/// A function with a body, found in the text.
struct Function<'code> {
    /// Its name.
    name: &'code str,
    /// The byte where its `fn` stands.
    position: usize,
    /// The text between the braces of its body.
    body: &'code str,
}

/// Every function of the library that calls itself and carries no deviation tag.
pub fn comments(library: &[SourceFile]) -> Vec<Comment> {
    library.iter().flat_map(recursive_functions).collect()
}

/// The functions of one file that call themselves and carry no deviation tag.
fn recursive_functions(file: &SourceFile) -> Vec<Comment> {
    let production = production_part(&file.text);
    let lines: Vec<&str> = production.lines().collect();
    let code = without_comment_lines(production);
    functions(&code)
        .into_iter()
        .filter(calls_itself)
        .map(|function| (function.name, line_number_at(&code, function.position)))
        .filter(|(_, line)| !has_tag_near(&lines, line.saturating_sub(1)))
        .map(|(name, line)| {
            let message = format!("`{name}` calls itself; recursion is not allowed");
            Comment::at_line(&file.shown, line, message)
        })
        .collect()
}

/// Every function of `code` that has a body.
fn functions(code: &str) -> Vec<Function<'_>> {
    code.match_indices(FUNCTION_MARK)
        .filter(|(position, _)| starts_word(code, *position))
        .filter_map(|(position, _)| function_at(code, position))
        .collect()
}

/// The function whose `fn` stands at byte `position`, unless it has no body.
fn function_at(code: &str, position: usize) -> Option<Function<'_>> {
    let after_keyword = code.get(position..)?.strip_prefix(FUNCTION_MARK)?;
    let name = leading_identifier(after_keyword.trim_start());
    if name.is_empty() {
        return None;
    }
    let rest = after_keyword.get(body_start(after_keyword)?..)?;
    let body = braced_body(rest)?;
    Some(Function {
        name,
        position,
        body,
    })
}

/// The byte of the `{` that opens the body after a signature; none when a `;` ends the
/// signature first. Brackets and parentheses are skipped, so `[u8; 4]` ends nothing.
fn body_start(signature: &str) -> Option<usize> {
    let mut depth: usize = 0;
    for (index, character) in signature.char_indices() {
        match character {
            '(' | '[' => depth = depth.saturating_add(1),
            ')' | ']' => depth = depth.saturating_sub(1),
            '{' if depth == 0 => return Some(index),
            ';' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The text inside the braces that `text` starts with, up to the matching `}`.
fn braced_body(text: &str) -> Option<&str> {
    if !text.starts_with('{') {
        return None;
    }
    let mut depth: usize = 0;
    for (index, character) in text.char_indices() {
        depth = brace_depth_after(depth, character);
        if depth == 0 {
            return text.get(1..index);
        }
    }
    None
}

/// True when the body of `function` calls the function's own name.
fn calls_itself(function: &Function<'_>) -> bool {
    function
        .body
        .match_indices(function.name)
        .any(|(position, _)| is_own_call(function, position))
}

/// True when the name at byte `position` of the body is a call of the function itself.
fn is_own_call(function: &Function<'_>, position: usize) -> bool {
    let body = function.body;
    let before = body.get(..position).unwrap_or_default();
    let after_start = position.saturating_add(function.name.len());
    let after = body.get(after_start..).unwrap_or_default();
    starts_word(body, position) && after.starts_with('(') && is_own_receiver(before)
}

/// True when the text before a call names the function itself: nothing, `Self::` or `self.`.
fn is_own_receiver(before: &str) -> bool {
    if let Some(receiver) = before.strip_suffix('.') {
        let Some(rest) = receiver.strip_suffix("self") else {
            return false;
        };
        return !rest
            .ends_with(|character: char| is_identifier_char(character) || character == '.');
    }
    !is_other_path(before)
}

/// True when the text before a call ends in a path other than `Self::`, such as `Vec::`.
fn is_other_path(before: &str) -> bool {
    let Some(qualifier) = before.strip_suffix("::") else {
        return false;
    };
    let last_name = qualifier
        .rsplit(|character: char| !is_identifier_char(character))
        .next();
    last_name != Some("Self")
}
