//! Project tasks for Shruti.
//!
//! - `cargo xtask check` runs every rule of the code standard: format, clippy, tests, the code
//!   behind the cargo feature `kantha`, then the rules read from the sources themselves. It
//!   stops at the first group that fails.
//! - `cargo xtask trace` prints which tests cover which requirement.
//! - `cargo xtask same` runs the same-in-same-out guarantee test.

mod breach;
mod cargo;
mod deviations;
mod ids;
mod layers;
mod names;
mod output;
mod proto_copy;
mod recursion;
mod size;
mod source_files;
mod standard;
mod trace;
mod width;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// What `cargo xtask` prints when it is given no task or an unknown one.
const USAGE: &str = "usage: cargo xtask <check | trace | same>";

/// Runs the task named by the first argument.
fn main() -> ExitCode {
    let root = workspace_root();
    let task = std::env::args().nth(1);
    let passed = match task.as_deref() {
        Some("check") => check(&root),
        Some("trace") => trace::print(&root),
        Some("same") => cargo::same_in_same_out(&root),
        Some(_) | None => {
            output::complain(USAGE);
            false
        }
    };
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs the whole code standard in order and stops at the first group that fails.
fn check(root: &Path) -> bool {
    cargo::format_check(root)
        && cargo::clippy(root)
        && cargo::wasm(root)
        && cargo::tests(root)
        && cargo::kantha(root)
        && standard::check(root)
}

/// The workspace folder: the parent of this tool's own folder.
fn workspace_root() -> PathBuf {
    let tool_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    tool_folder.parent().unwrap_or(tool_folder).to_path_buf()
}
