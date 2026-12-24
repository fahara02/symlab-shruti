//! The worker's command line: `--key value` pairs, such as
//! `--engine moonshine --tokens tokens.txt --threads 4`. Each engine reads the keys it needs.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;

/// What is wrong with a command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgumentError {
    /// A word that is not a `--key`.
    NotAKey(String),
    /// A key without its value.
    NoValue(String),
    /// A key given twice.
    Twice(String),
    /// A key the engine needs, missing.
    Missing(&'static str),
    /// A value that should be a number and is not.
    NotANumber(&'static str),
    /// An argument that is not Unicode.
    NotUnicode,
    /// An engine this worker was not built with.
    UnknownEngine(String),
}

impl fmt::Display for ArgumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArgumentError::NotAKey(word) => write!(formatter, "expected --key, found {word}"),
            ArgumentError::NoValue(key) => write!(formatter, "--{key} needs a value"),
            ArgumentError::Twice(key) => write!(formatter, "--{key} given twice"),
            ArgumentError::Missing(key) => write!(formatter, "--{key} is needed"),
            ArgumentError::NotANumber(key) => write!(formatter, "--{key} needs a number"),
            ArgumentError::NotUnicode => formatter.write_str("an argument is not Unicode"),
            ArgumentError::UnknownEngine(engine) => {
                write!(formatter, "engine {engine} is not built into this worker")
            }
        }
    }
}

impl std::error::Error for ArgumentError {}

/// The parsed command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    values: BTreeMap<String, String>,
}

impl Arguments {
    /// Parses `--key value` pairs (the program's name already taken off).
    ///
    /// # Errors
    ///
    /// The first thing wrong.
    pub fn parse(words: impl IntoIterator<Item = OsString>) -> Result<Arguments, ArgumentError> {
        let mut values = BTreeMap::new();
        let mut words = words.into_iter();
        while let Some(word) = words.next() {
            let word = word.into_string().map_err(|_| ArgumentError::NotUnicode)?;
            let Some(key) = word.strip_prefix("--") else {
                return Err(ArgumentError::NotAKey(word));
            };
            let value = words
                .next()
                .ok_or_else(|| ArgumentError::NoValue(key.to_owned()))?
                .into_string()
                .map_err(|_| ArgumentError::NotUnicode)?;
            if values.insert(key.to_owned(), value).is_some() {
                return Err(ArgumentError::Twice(key.to_owned()));
            }
        }
        Ok(Arguments { values })
    }

    /// The value of a key, if given.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// The value of a key that must be given.
    ///
    /// # Errors
    ///
    /// [`ArgumentError::Missing`].
    pub fn require(&self, key: &'static str) -> Result<&str, ArgumentError> {
        self.get(key).ok_or(ArgumentError::Missing(key))
    }

    /// A number, or `default` when the key is not given.
    ///
    /// # Errors
    ///
    /// [`ArgumentError::NotANumber`].
    pub fn number(&self, key: &'static str, default: u32) -> Result<u32, ArgumentError> {
        self.get(key).map_or(Ok(default), |value| {
            value.parse().map_err(|_| ArgumentError::NotANumber(key))
        })
    }

    /// The languages of `--languages a,b`; empty when not given, meaning any.
    #[must_use]
    pub fn languages(&self) -> Vec<String> {
        self.get("languages")
            .map(|list| {
                list.split(',')
                    .filter(|code| !code.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<Arguments, ArgumentError> {
        Arguments::parse(words.iter().map(OsString::from))
    }

    #[test]
    fn pairs_are_read() {
        let arguments = parse(&["--engine", "moonshine", "--threads", "4"]).unwrap();
        assert_eq!(arguments.get("engine"), Some("moonshine"));
        assert_eq!(arguments.number("threads", 1), Ok(4));
        assert_eq!(arguments.number("missing", 1), Ok(1));
        assert!(arguments.languages().is_empty());
    }

    #[test]
    fn wrong_lines_are_named() {
        assert_eq!(
            parse(&["engine"]),
            Err(ArgumentError::NotAKey("engine".to_owned()))
        );
        assert_eq!(
            parse(&["--engine"]),
            Err(ArgumentError::NoValue("engine".to_owned()))
        );
        let twice = parse(&["--a", "1", "--a", "2"]);
        assert_eq!(twice, Err(ArgumentError::Twice("a".to_owned())));
    }
}
