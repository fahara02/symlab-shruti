//! Reading the Rust files the checks look at, and the plain-text helpers the checks share:
//! where the unit tests of a file start, which lines are comments, which line a byte is on.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The line, at column 0, from which a source file holds only tests.
const TEST_MARK: &str = "#[cfg(test)]";

/// One Rust file read from disk.
pub struct SourceFile {
    /// The path from the workspace folder, with `/` between its parts, for messages.
    pub shown: String,
    /// The path from the workspace folder.
    pub relative: PathBuf,
    /// The whole text of the file.
    pub text: String,
}

/// The Rust files of the workspace, grouped by the rules that apply to them.
pub struct Sources {
    /// `crates/*/src/**/*.rs`: library code and its unit tests.
    pub library: Vec<SourceFile>,
    /// `crates/*/tests/**/*.rs`: integration tests.
    pub tests: Vec<SourceFile>,
    /// `xtask/**/*.rs`: this tool.
    pub tools: Vec<SourceFile>,
}

impl Sources {
    /// Reads every Rust file under `crates/` and `xtask/` of the workspace at `root`.
    pub fn load(root: &Path) -> io::Result<Self> {
        let mut library = Vec::new();
        let mut tests = Vec::new();
        let (mut crate_folders, _) = folder_contents(&root.join("crates"))?;
        crate_folders.sort();
        for crate_folder in crate_folders {
            library.extend(read_tree(root, &crate_folder.join("src"))?);
            tests.extend(read_tree(root, &crate_folder.join("tests"))?);
        }
        let tools = read_tree(root, &root.join("xtask"))?;
        Ok(Self {
            library,
            tests,
            tools,
        })
    }

    /// Every file: library first, then integration tests, then this tool.
    pub fn all(&self) -> Vec<&SourceFile> {
        self.library
            .iter()
            .chain(&self.tests)
            .chain(&self.tools)
            .collect()
    }
}

/// Reads every `.rs` file under `folder`, sorted by path. Walks with a list of folders still
/// to visit instead of recursion; skips `target` folders.
fn read_tree(root: &Path, folder: &Path) -> io::Result<Vec<SourceFile>> {
    let mut files = Vec::new();
    let mut waiting = vec![folder.to_path_buf()];
    while let Some(current) = waiting.pop() {
        let (folders, rust_files) = folder_contents(&current)?;
        waiting.extend(folders);
        for path in rust_files {
            files.push(read_file(root, path)?);
        }
    }
    files.sort_by(|left, right| left.shown.cmp(&right.shown));
    Ok(files)
}

/// The subfolders (except `target`) and the `.rs` files directly inside `folder`; both empty
/// when the folder does not exist.
fn folder_contents(folder: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut folders = Vec::new();
    let mut rust_files = Vec::new();
    if !folder.is_dir() {
        return Ok((folders, rust_files));
    }
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() && !path.ends_with("target") {
            folders.push(path);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            rust_files.push(path);
        }
    }
    Ok((folders, rust_files))
}

/// Reads one file and names it by its path from the workspace folder.
fn read_file(root: &Path, path: PathBuf) -> io::Result<SourceFile> {
    let text = fs::read_to_string(&path)?;
    let relative = path
        .strip_prefix(root)
        .map_or_else(|_| path.clone(), Path::to_path_buf);
    let shown = relative.to_string_lossy().replace('\\', "/");
    Ok(SourceFile {
        shown,
        relative,
        text,
    })
}

/// The byte where the unit tests of a file start: the first line that begins with
/// `#[cfg(test)]` at column 0, or the end of the text when there is none.
pub fn test_start(text: &str) -> usize {
    if text.starts_with(TEST_MARK) {
        return 0;
    }
    let marked_line = format!("\n{TEST_MARK}");
    text.find(marked_line.as_str())
        .map_or(text.len(), |position| position.saturating_add(1))
}

/// The part of a file before its unit tests.
pub fn production_part(text: &str) -> &str {
    text.get(..test_start(text)).unwrap_or(text)
}

/// True for a line that holds only a comment: `//`, `///` or `//!`.
pub fn is_comment_line(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

/// The text with every comment line emptied; line numbers stay the same.
pub fn without_comment_lines(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| if is_comment_line(line) { "\n" } else { line })
        .collect()
}

/// The number, counted from 1, of the line that holds byte `position` of `text`.
pub fn line_number_at(text: &str, position: usize) -> usize {
    let before = text.get(..position).unwrap_or(text);
    before.matches('\n').count().saturating_add(1)
}

/// True for a character that can be part of a Rust name.
pub fn is_identifier_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// True when byte `position` of `text` is not in the middle of a name.
pub fn starts_word(text: &str, position: usize) -> bool {
    text.get(..position)
        .and_then(|before| before.chars().next_back())
        .is_none_or(|previous| !is_identifier_char(previous))
}

/// The name at the start of `text`; empty when `text` does not start with one.
pub fn leading_identifier(text: &str) -> &str {
    let end = text
        .find(|character: char| !is_identifier_char(character))
        .unwrap_or(text.len());
    text.get(..end).unwrap_or_default()
}

/// The depth of `{ }` nesting after `character`, given the depth before it.
pub fn brace_depth_after(depth: usize, character: char) -> usize {
    match character {
        '{' => depth.saturating_add(1),
        '}' => depth.saturating_sub(1),
        _ => depth,
    }
}
