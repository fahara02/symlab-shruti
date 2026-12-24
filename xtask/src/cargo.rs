//! The groups of `check` that cargo runs itself, and the `same` task.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use crate::output;

/// Group 1: the code is formatted as `rustfmt.toml` says.
pub fn format_check(root: &Path) -> bool {
    run(root, "format", &["fmt", "--all", "--", "--check"])
}

/// Group 2: clippy finds nothing, with every warning an error.
pub fn clippy(root: &Path) -> bool {
    let arguments = [
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ];
    run(root, "clippy", &arguments)
}

/// Group 3: the core builds for the browser (`wasm32-unknown-unknown`), so that a browser
/// package can follow the same rules as the server. The target must be installed.
pub fn wasm(root: &Path) -> bool {
    let arguments = [
        "build",
        "-p",
        "shruti-core",
        "--target",
        "wasm32-unknown-unknown",
    ];
    run(root, "wasm", &arguments)
}

/// Group 4: every test of the workspace passes.
pub fn tests(root: &Path) -> bool {
    run(root, "tests", &["test", "--workspace"])
}

/// The `same` task: the same commands always give the same events.
pub fn same_in_same_out(root: &Path) -> bool {
    let arguments = [
        "test",
        "-p",
        "shruti-core",
        "--test",
        "same_in_same_out",
        "--",
        "--nocapture",
    ];
    run(root, "same in, same out", &arguments)
}

/// Runs cargo with `arguments` in the workspace folder; true when it succeeds.
fn run(root: &Path, title: &str, arguments: &[&str]) -> bool {
    output::say(&format!("== {title}: cargo {}", arguments.join(" ")));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    match Command::new(cargo)
        .args(arguments)
        .current_dir(root)
        .status()
    {
        Ok(status) if status.success() => {
            output::say(&format!("ok    {title}"));
            true
        }
        Ok(status) => {
            output::complain(&format!("FAIL  {title}: cargo ended with {status}"));
            false
        }
        Err(error) => {
            output::complain(&format!("FAIL  {title}: cargo did not start: {error}"));
            false
        }
    }
}
