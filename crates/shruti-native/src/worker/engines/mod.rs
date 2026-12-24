//! The engines built into this worker, by cargo feature, and the choice among them by
//! `--engine`. Every model file is checked to exist before a runtime sees its path: some
//! runtimes end the process on a missing file.

#[cfg(feature = "tflite")]
mod litert;
#[cfg(feature = "onnx")]
mod onnx;
#[cfg(feature = "sherpa")]
mod sherpa;
#[cfg(feature = "tflite")]
mod tflite;
#[cfg(feature = "tflite")]
mod vocabulary;
#[cfg(feature = "whisper")]
mod whisper;
#[cfg(feature = "tflite")]
mod windows;

use std::fmt;
use std::path::Path;

use crate::worker::Engine;
use crate::worker::arguments::{ArgumentError, Arguments};

/// Threads a runtime uses when `--threads` is not given.
const THREADS_DEFAULT: u32 = 1;

/// Why an engine was not loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The command line is wrong.
    Arguments(ArgumentError),
    /// A model file named on the command line does not exist.
    NoFile(&'static str),
    /// The runtime refused the model.
    Refused(&'static str),
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Arguments(error) => write!(formatter, "{error}"),
            LoadError::NoFile(key) => write!(formatter, "the file of {key} does not exist"),
            LoadError::Refused(what) => write!(formatter, "the runtime did not load the {what}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ArgumentError> for LoadError {
    fn from(error: ArgumentError) -> LoadError {
        LoadError::Arguments(error)
    }
}

/// Loads the engine `--engine` names.
///
/// # Errors
///
/// A wrong command line, a missing file, or a model the runtime refused.
pub fn load(arguments: &Arguments) -> Result<Box<dyn Engine>, Box<dyn std::error::Error>> {
    let kind = arguments.require("engine")?;
    let engine: Box<dyn Engine> = match kind {
        #[cfg(feature = "sherpa")]
        "moonshine" | "transducer" | "nemo-transducer" => {
            Box::new(sherpa::SherpaRecogniser::load(kind, arguments)?)
        }
        #[cfg(feature = "sherpa")]
        "silero-vad" => Box::new(sherpa::SherpaDetector::load(arguments)?),
        #[cfg(feature = "whisper")]
        "whisper" => Box::new(whisper::WhisperRecogniser::load(arguments)?),
        #[cfg(feature = "tflite")]
        "moonshine-tflite" => Box::new(tflite::MoonshineTflite::load(arguments)?),
        #[cfg(feature = "onnx")]
        "silero-onnx" => Box::new(onnx::SileroDetector::load(arguments)?),
        other => return Err(Box::new(ArgumentError::UnknownEngine(other.to_owned()))),
    };
    Ok(engine)
}

/// The languages an engine serves; empty serves all.
#[cfg(any(feature = "sherpa", feature = "whisper", feature = "tflite"))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Languages(Vec<String>);

#[cfg(any(feature = "sherpa", feature = "whisper", feature = "tflite"))]
impl Languages {
    /// The languages of `--languages`.
    #[cfg(feature = "whisper")]
    pub(crate) fn of(arguments: &Arguments) -> Languages {
        Languages(arguments.languages())
    }

    /// The languages of `--languages`, or `default` when it is not given: an engine whose model
    /// hears fewer languages than all serves only those unless the host says otherwise.
    #[cfg(any(feature = "sherpa", feature = "tflite"))]
    pub(crate) fn or(arguments: &Arguments, default: &[&str]) -> Languages {
        if arguments.get("languages").is_some() {
            Languages(arguments.languages())
        } else {
            Languages(default.iter().map(|code| (*code).to_owned()).collect())
        }
    }

    /// True when it serves this language.
    pub(crate) fn serves(&self, code: &str) -> bool {
        self.0.is_empty() || self.0.iter().any(|served| served == code)
    }
}

/// The path of a model file that must be given and must exist.
pub(crate) fn existing_file(arguments: &Arguments, key: &'static str) -> Result<String, LoadError> {
    let path = arguments.require(key)?;
    if !Path::new(path).is_file() {
        return Err(LoadError::NoFile(key));
    }
    Ok(path.to_owned())
}

/// The path of a model file that may be given; when given, it must exist.
#[cfg(feature = "sherpa")]
pub(crate) fn optional_file(
    arguments: &Arguments,
    key: &'static str,
) -> Result<Option<String>, LoadError> {
    match arguments.get(key) {
        None => Ok(None),
        Some(_) => existing_file(arguments, key).map(Some),
    }
}

/// The number of threads of `--threads`.
pub(crate) fn threads(arguments: &Arguments) -> Result<u32, LoadError> {
    Ok(arguments.number("threads", THREADS_DEFAULT)?.max(1))
}

#[cfg(all(test, any(feature = "sherpa", feature = "tflite")))]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn arguments(words: &[&str]) -> Arguments {
        Arguments::parse(words.iter().map(OsString::from)).unwrap_or_default()
    }

    // covers: REQ-NATIVE-004
    #[test]
    fn a_single_language_engine_serves_its_language_unless_told_otherwise() {
        let english = Languages::or(&arguments(&[]), &["en"]);
        assert!(english.serves("en") && !english.serves("bn"));
        let told = Languages::or(&arguments(&["--languages", "en,bn"]), &["en"]);
        assert!(told.serves("bn") && !told.serves("de"));
    }
}
