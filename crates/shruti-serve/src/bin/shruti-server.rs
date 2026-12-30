//! The `shruti-server` binary: a Shruti hub with every transport, from a TOML config file.
//!
//! ```text
//! shruti-server --config <file> [--check-config]
//! shruti-server --demo [--listen <address>]
//! ```
//!
//! `--demo` runs a whole server on this computer with nothing to set up: scripted words, a small
//! form, the console page at the printed URL.
//!
//! `--check-config` reads and checks the file (and the environment variables it names) and
//! exits: 0 when it is good, 2 with every problem otherwise. Ctrl-C or SIGTERM drains the server
//! and stops it (exit 0); a second one stops it at once, with its journal whole. See
//! `docs/server.md`.

use std::process::ExitCode;

use shruti_serve::{app, config, demo, log};

/// Exit code of a config that cannot be read or does not fit.
const EXIT_CONFIG: u8 = 2;
/// Exit code of a server that could not start.
const EXIT_START: u8 = 3;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(asked) = parse(&arguments) else {
        let usage = "--config <file> [--check-config] | --demo [--listen <address>]";
        log::line("usage", &[("arguments", &usage)]);
        return ExitCode::from(EXIT_CONFIG);
    };
    let Some((text, check_only)) = config_text(asked) else {
        log::line("config-unreadable", &[]);
        return ExitCode::from(EXIT_CONFIG);
    };
    let plan = match config::check(&text, &|name| std::env::var(name).ok()) {
        Ok(plan) => plan,
        Err(problems) => {
            for problem in &problems {
                log::line("config-problem", &[("problem", problem)]);
            }
            return ExitCode::from(EXIT_CONFIG);
        }
    };
    if check_only {
        log::line("config-good", &[]);
        return ExitCode::SUCCESS;
    }
    serve(plan)
}

/// The config's text and whether only its check is asked for.
fn config_text(asked: Asked<'_>) -> Option<(String, bool)> {
    match asked {
        Asked::Config { path, check_only } => std::fs::read_to_string(path)
            .ok()
            .map(|text| (text, check_only)),
        Asked::Demo { listen } => Some((demo::config(listen), false)),
    }
}

/// What the command line asks for.
enum Asked<'a> {
    /// A server from a config file, or only its check.
    Config { path: &'a str, check_only: bool },
    /// The demo, at an address.
    Demo { listen: &'a str },
}

/// Reads the command line.
fn parse(arguments: &[String]) -> Option<Asked<'_>> {
    let mut path = None;
    let mut check_only = false;
    let mut demo = false;
    let mut listen = demo::DEMO_ADDRESS;
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--config" => path = Some(words.next()?.as_str()),
            "--check-config" => check_only = true,
            "--demo" => demo = true,
            "--listen" => listen = words.next()?.as_str(),
            _ => return None,
        }
    }
    match (demo, path) {
        (true, None) => Some(Asked::Demo { listen }),
        (false, Some(path)) => Some(Asked::Config { path, check_only }),
        (true, Some(_)) | (false, None) => None,
    }
}

/// Runs the server on a runtime whose blocking pool is bounded as the config says.
fn serve(plan: config::Plan) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .max_blocking_threads(plan.blocking_threads_max)
        .build();
    let Ok(runtime) = runtime else {
        log::line("runtime-failed", &[]);
        return ExitCode::from(EXIT_START);
    };
    let ran = runtime.block_on(async {
        let (signal, signals) = tokio::sync::mpsc::channel(SIGNALS_MAX);
        drop(tokio::spawn(forward_signals(signal)));
        app::run(plan, signals).await
    });
    // A hearing still under way on the blocking pool does not hold the exit.
    runtime.shutdown_timeout(RUNTIME_STOP_MAX);
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            log::line("start-failed", &[("why", &format!("{why:?}"))]);
            ExitCode::from(EXIT_START)
        }
    }
}

/// Signals waiting to be read: the first drains, the second stops at once.
const SIGNALS_MAX: usize = 4;
/// How long the runtime waits for its tasks after the server stopped.
const RUNTIME_STOP_MAX: std::time::Duration = std::time::Duration::from_secs(1);

/// Sends `()` for every Ctrl-C, and every SIGTERM where there is one.
async fn forward_signals(signal: tokio::sync::mpsc::Sender<()>) {
    #[cfg(unix)]
    let mut terminate =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    #[cfg(not(unix))]
    let mut terminate = None;
    while stop_signal(&mut terminate).await {
        if signal.send(()).await.is_err() {
            return;
        }
    }
}

/// What tells this process to stop besides Ctrl-C: SIGTERM, where there is one.
#[cfg(unix)]
type Terminate = tokio::signal::unix::Signal;
/// What tells this process to stop besides Ctrl-C: nothing here.
#[cfg(not(unix))]
type Terminate = std::convert::Infallible;

/// Waits for the next Ctrl-C or SIGTERM; false when no more can come.
async fn stop_signal(terminate: &mut Option<Terminate>) -> bool {
    #[cfg(unix)]
    {
        if let Some(terminate) = terminate.as_mut() {
            return tokio::select! {
                interrupt = tokio::signal::ctrl_c() => interrupt.is_ok(),
                terminated = terminate.recv() => terminated.is_some(),
            };
        }
    }
    #[cfg(not(unix))]
    let _none: &mut Option<Terminate> = terminate;
    tokio::signal::ctrl_c().await.is_ok()
}
