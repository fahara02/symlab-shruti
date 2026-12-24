//! `shruti-bench`: plays the test clips of a manifest through its recognisers and reports how
//! good each is, per language: a plain table on stdout, and the JSON report in a file.
//!
//! ```text
//! shruti-bench <manifest.toml | manifest.json> [--json <report.json>] [--check]
//! ```
//!
//! `--check` checks the manifest, its clips and its recognisers' settings, and starts nothing.
//! Keys come from the environment variables the manifest names; this binary is the only part
//! that reads the environment. Nothing but the table, the report and named problems is written:
//! no sound, no transcript and no heard text.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use shruti_bench::entrants::{EntrantPlan, plans};
use shruti_bench::manifest::Format;
use shruti_bench::{Bench, Entrant, Manifest, run};
use shruti_hear::SystemClock;

/// How to call it.
const USAGE: &str = "usage: shruti-bench <manifest.toml|manifest.json> [--json <report.json>] \
                     [--check]";

/// What the command line asks for.
struct Arguments {
    /// The manifest.
    manifest: PathBuf,
    /// Where the JSON report goes, if anywhere.
    json: Option<PathBuf>,
    /// Check only.
    check: bool,
}

fn main() -> ExitCode {
    let arguments = match arguments(std::env::args().skip(1)) {
        Ok(arguments) => arguments,
        Err(problem) => return fail(&[problem, USAGE.to_owned()], 2),
    };
    let (bench, plans) = match prepare(&arguments.manifest) {
        Ok(prepared) => prepared,
        Err(problems) => return fail(&problems, 2),
    };
    if arguments.check {
        let names: Vec<&str> = plans.iter().map(EntrantPlan::name).collect();
        let line = format!(
            "manifest ok: {} clips, recognisers {}",
            bench.clips.len(),
            names.join(", ")
        );
        return show(&line);
    }
    let mut entrants: Vec<Entrant> = plans.into_iter().map(EntrantPlan::start).collect();
    let report = run(&bench, &mut entrants, &SystemClock::new());
    if let Some(path) = &arguments.json {
        let written = report
            .json()
            .and_then(|json| std::fs::write(path, json).map_err(|error| error.kind().to_string()));
        if let Err(problem) = written {
            return fail(&[format!("report: cannot be written ({problem})")], 1);
        }
    }
    show(&report.table())
}

/// Reads the command line.
fn arguments(mut words: impl Iterator<Item = String>) -> Result<Arguments, String> {
    let mut manifest = None;
    let mut json = None;
    let mut check = false;
    while let Some(word) = words.next() {
        match word.as_str() {
            "--json" => json = Some(PathBuf::from(words.next().ok_or("--json: no path")?)),
            "--check" => check = true,
            _ if word.starts_with('-') || manifest.is_some() => {
                return Err(format!("unknown argument {word}"));
            }
            _ => manifest = Some(PathBuf::from(word)),
        }
    }
    let manifest = manifest.ok_or("no manifest given")?;
    Ok(Arguments {
        manifest,
        json,
        check,
    })
}

/// Reads and checks the manifest, its clips and its recognisers.
fn prepare(path: &Path) -> Result<(Bench, Vec<EntrantPlan>), Vec<String>> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| vec![format!("manifest: cannot be read ({})", error.kind())])?;
    let manifest = Manifest::parse(&text, Format::of(path)).map_err(|problem| vec![problem])?;
    let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let read = |clip: &Path| std::fs::read(folder.join(clip));
    let bench = Bench::check(&manifest, &read)?;
    let environment = |name: &str| std::env::var(name).ok();
    let plans = plans(&manifest, &bench, &environment)?;
    Ok((bench, plans))
}

/// Writes text to stdout.
fn show(text: &str) -> ExitCode {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| writeln!(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_closed) => ExitCode::from(1),
    }
}

/// Writes problems to stderr and returns the exit code.
fn fail(problems: &[String], code: u8) -> ExitCode {
    let mut error = std::io::stderr().lock();
    for problem in problems {
        if writeln!(error, "shruti-bench: {problem}").is_err() {
            break;
        }
    }
    ExitCode::from(code)
}
