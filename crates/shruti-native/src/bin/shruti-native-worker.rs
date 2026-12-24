//! The worker: loads one engine and answers jobs on stdin and stdout until told to stop.
//! `shruti-native-worker --engine <kind> [--key value ...]`; see `docs/native.md` for the kinds
//! and their keys. A worker is started by `shruti_native::NativeRecogniser`, never by hand.
//!
//! Exit codes: 0 stopped, 1 the stream broke, 2 the engine could not be loaded, 64 a wrong
//! command line. Error output names what went wrong, never sound or text.

use std::io::{self, BufReader, Write};
use std::process::ExitCode;

use shruti_native::worker::arguments::{ArgumentError, Arguments};
use shruti_native::worker::{Engine, isolate, serve};

/// Exit code: the engine could not be loaded.
const EXIT_NOT_LOADED: u8 = 2;

/// Exit code: a wrong command line.
const EXIT_USAGE: u8 = 64;

fn main() -> ExitCode {
    let arguments = match Arguments::parse(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => return complain(&error, EXIT_USAGE),
    };
    isolate::prefer_for_out_of_memory();
    let mut output: Box<dyn Write> = match isolate::protocol_output() {
        Ok(protocol) => Box::new(protocol),
        Err(_) => Box::new(io::stdout()),
    };
    if let Err(error) = limit(&arguments) {
        return complain(&error, EXIT_USAGE);
    }
    let mut engine = match load(&arguments) {
        Ok(engine) => engine,
        Err(error) => return complain(&error, EXIT_NOT_LOADED),
    };
    let mut input = BufReader::new(io::stdin().lock());
    match serve(engine.as_mut(), &mut input, &mut output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => complain(&error, 1),
    }
}

/// Applies `--memory-mb`, when given.
fn limit(arguments: &Arguments) -> Result<(), ArgumentError> {
    let mebibytes = arguments.number("memory-mb", 0)?;
    if mebibytes > 0 && isolate::limit_memory(mebibytes).is_err() {
        let _said = writeln!(io::stderr(), "memory limit not set");
    }
    Ok(())
}

/// Loads the engine the command line names.
#[cfg(any(
    feature = "sherpa",
    feature = "whisper",
    feature = "onnx",
    feature = "tflite"
))]
fn load(arguments: &Arguments) -> Result<Box<dyn Engine>, Box<dyn std::error::Error>> {
    shruti_native::worker::engines::load(arguments)
}

/// No engine is built into this worker.
#[cfg(not(any(
    feature = "sherpa",
    feature = "whisper",
    feature = "onnx",
    feature = "tflite"
)))]
fn load(arguments: &Arguments) -> Result<Box<dyn Engine>, Box<dyn std::error::Error>> {
    let engine = arguments.get("engine").unwrap_or_default().to_owned();
    Err(Box::new(ArgumentError::UnknownEngine(engine)))
}

/// Says what went wrong on the error output and exits with `code`.
fn complain(error: &dyn std::fmt::Display, code: u8) -> ExitCode {
    let _said = writeln!(io::stderr(), "shruti-native-worker: {error}");
    ExitCode::from(code)
}
