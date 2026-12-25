//! The manifest: the languages, the test clips and the recognisers to compare, written in TOML
//! or JSON, and its check into a [`Bench`] of clips ready to be heard. Every problem is named at
//! once, by its place in the manifest, and never with a word of a transcript.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use shruti_core::{Language, LanguageDraft, Script};

use crate::align::WORDS_MAX;
use crate::wav::{Sound, read_wav};

/// The manifest as written. Unknown keys are refused.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Settings of the whole bench.
    #[serde(default)]
    pub bench: BenchSection,
    /// The languages of the clips.
    pub languages: Vec<LanguageSection>,
    /// The clips.
    pub clips: Vec<ClipSection>,
    /// The recognisers, by name.
    #[serde(default)]
    pub recognisers: BTreeMap<String, RecogniserSection>,
}

/// `[bench]`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BenchSection {
    /// The time each hearing has, unless its recogniser says otherwise.
    pub budget_ms: Option<u64>,
}

/// One `[[languages]]`: the parts of a `shruti_core::LanguageDraft` the bench compares with.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageSection {
    /// The code, such as `"en"`.
    pub code: String,
    /// Words recognisers should expect; sent with every hearing.
    #[serde(default)]
    pub words: Vec<String>,
    /// Words whose change alters the meaning: sides, negations, units.
    #[serde(default)]
    pub decisive: Vec<String>,
    /// Whether every word holding a digit is decisive; true unless set.
    pub digits_are_decisive: Option<bool>,
    /// Groups of words that mean the same, such as `["18", "eighteen"]`.
    #[serde(default)]
    pub equivalents: Vec<Vec<String>>,
}

/// One `[[clips]]`.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSection {
    /// A name of its own, for the report.
    pub name: String,
    /// The WAV file, from the manifest's folder.
    pub sound: PathBuf,
    /// The code of its language.
    pub language: String,
    /// What was said in it: the reference transcript.
    pub said: String,
}

impl fmt::Debug for ClipSection {
    /// No transcript in a log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClipSection")
            .field("name", &self.name)
            .field("language", &self.language)
            .finish_non_exhaustive()
    }
}

/// One `[recognisers.<name>]`, told apart by `kind`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
#[non_exhaustive]
pub enum RecogniserSection {
    /// A `shruti-native` worker.
    Native {
        /// The worker program.
        worker: PathBuf,
        /// Its arguments: engine, model files, threads.
        #[serde(default)]
        arguments: Vec<String>,
        /// Variables set for it.
        #[serde(default)]
        environment: BTreeMap<String, String>,
        /// Time it has to load its model, in seconds.
        start_seconds: Option<u64>,
        /// The sample rate it takes; 16000 unless set.
        sample_rate_hz: Option<u32>,
        /// The time each hearing has; the bench's budget unless set.
        budget_ms: Option<u64>,
        /// The languages it is tried on; all unless set.
        languages: Option<Vec<String>>,
    },
    /// A server that speaks the Whisper-style transcription interface.
    Http {
        /// Its address.
        url: String,
        /// The model to ask for.
        model: String,
        /// The environment variable that holds the key. Only the binary reads it.
        key_env: Option<String>,
        /// Whether plain `http://` may leave this computer.
        #[serde(default)]
        allow_plain_http: bool,
        /// The sample rate it takes; 16000 unless set.
        sample_rate_hz: Option<u32>,
        /// The time each hearing has; the bench's budget unless set.
        budget_ms: Option<u64>,
        /// The languages it is tried on; all unless set.
        languages: Option<Vec<String>>,
    },
}

/// Settings every recogniser has, whatever its kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Common {
    /// The sample rate it takes; clips at another rate are changed to it. 16000 unless set.
    pub sample_rate_hz: Option<u32>,
    /// The time each hearing has; the bench's budget unless set.
    pub budget_ms: Option<u64>,
    /// The languages it is tried on; all unless set.
    pub languages: Option<Vec<String>>,
}

impl RecogniserSection {
    /// The settings every kind has.
    #[must_use]
    pub fn common(&self) -> Common {
        match self {
            RecogniserSection::Native {
                sample_rate_hz,
                budget_ms,
                languages,
                ..
            }
            | RecogniserSection::Http {
                sample_rate_hz,
                budget_ms,
                languages,
                ..
            } => Common {
                sample_rate_hz: *sample_rate_hz,
                budget_ms: *budget_ms,
                languages: languages.clone(),
            },
        }
    }
}

/// How a manifest is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// TOML.
    Toml,
    /// JSON.
    Json,
}

impl Format {
    /// JSON for a file ending in `.json`, TOML otherwise.
    #[must_use]
    pub fn of(path: &Path) -> Format {
        let json = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if json { Format::Json } else { Format::Toml }
    }
}

impl Manifest {
    /// Reads a manifest's text.
    ///
    /// # Errors
    ///
    /// Where it is not a manifest. The message stops before any quoted value, so no
    /// transcript is shown.
    pub fn parse(text: &str, format: Format) -> Result<Manifest, String> {
        match format {
            Format::Toml => toml::from_str(text).map_err(|error| {
                let line = error
                    .span()
                    .and_then(|span| text.get(..span.start))
                    .map_or(0, |before| before.lines().count());
                format!("manifest, line {line}: {}", unquoted(error.message()))
            }),
            Format::Json => serde_json::from_str(text).map_err(|error| {
                let shown = error.to_string();
                format!("manifest, line {}: {}", error.line(), unquoted(&shown))
            }),
        }
    }
}

/// A message up to its first quoted value.
fn unquoted(message: &str) -> &str {
    message.split('"').next().unwrap_or_default().trim_end()
}

/// The clips of a checked manifest, read and ready to be heard.
#[derive(Clone, Debug)]
pub struct Bench {
    /// The languages, by code.
    pub languages: BTreeMap<String, Language>,
    /// The clips, in the manifest's order.
    pub clips: Vec<Clip>,
    /// The budget of a hearing when a recogniser names none.
    pub budget_ms: u64,
}

/// One clip, read.
#[derive(Clone)]
pub struct Clip {
    /// Its name.
    pub name: String,
    /// The code of its language.
    pub language: String,
    /// What was said.
    pub said: String,
    /// Its sound.
    pub sound: Sound,
}

impl fmt::Debug for Clip {
    /// No transcript and no sample in a log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Clip")
            .field("name", &self.name)
            .field("language", &self.language)
            .field("sound", &self.sound)
            .finish_non_exhaustive()
    }
}

/// The budget of a hearing when neither the bench nor the recogniser names one.
pub const BUDGET_DEFAULT_MS: u64 = 30_000;

impl Bench {
    /// Checks a manifest's languages and clips, reading each clip's file with `read`, which is
    /// given the path as written.
    ///
    /// # Errors
    ///
    /// Every problem found, each named by its place in the manifest.
    pub fn check(
        manifest: &Manifest,
        read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Bench, Vec<String>> {
        let mut problems = Vec::new();
        let languages = languages(&manifest.languages, &mut problems);
        let clips = clips(manifest, &languages, read, &mut problems);
        if manifest.bench.budget_ms == Some(0) {
            problems.push("bench.budget_ms: must be above 0".to_owned());
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let budget_ms = manifest.bench.budget_ms.unwrap_or(BUDGET_DEFAULT_MS);
        Ok(Bench {
            languages,
            clips,
            budget_ms,
        })
    }
}

/// The languages, checked as the core checks them.
fn languages(
    sections: &[LanguageSection],
    problems: &mut Vec<String>,
) -> BTreeMap<String, Language> {
    let mut checked = BTreeMap::new();
    for (index, section) in sections.iter().enumerate() {
        let place = format!("languages[{index}]");
        match crate::language(&draft(section)) {
            Ok(language) => {
                if checked.insert(section.code.clone(), language).is_some() {
                    problems.push(format!("{place}.code: a second language with this code"));
                }
            }
            Err(found) => {
                problems.extend(found.iter().map(|problem| format!("{place}: {problem:?}")))
            }
        }
    }
    if sections.is_empty() {
        problems.push("languages: none given".to_owned());
    }
    checked
}

/// A language section as the core's draft. Scripts are not compared, so every script is
/// allowed.
fn draft(section: &LanguageSection) -> LanguageDraft {
    let scripts = [
        Script::Latin,
        Script::Bengali,
        Script::Devanagari,
        Script::Arabic,
        Script::Cyrillic,
        Script::Greek,
        Script::Han,
        Script::Other,
    ];
    LanguageDraft {
        words: section.words.clone(),
        decisive: section.decisive.clone(),
        digits_are_decisive: section.digits_are_decisive.unwrap_or(true),
        equivalents: section.equivalents.clone(),
        ..LanguageDraft::new(&section.code, &scripts)
    }
}

/// The clips, each read and checked.
fn clips(
    manifest: &Manifest,
    languages: &BTreeMap<String, Language>,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
    problems: &mut Vec<String>,
) -> Vec<Clip> {
    let mut names = BTreeSet::new();
    let mut clips = Vec::with_capacity(manifest.clips.len());
    for (index, section) in manifest.clips.iter().enumerate() {
        let place = format!("clips[{index}]");
        if section.name.is_empty() || !names.insert(section.name.as_str()) {
            problems.push(format!("{place}.name: empty or used twice"));
        }
        if !languages.contains_key(&section.language) {
            problems.push(format!("{place}.language: not one of the languages"));
        }
        if section.said.split_whitespace().count() > WORDS_MAX {
            problems.push(format!("{place}.said: more than {WORDS_MAX} words"));
        }
        match clip_sound(section, read) {
            Ok(sound) => clips.push(clip(section, sound)),
            Err(problem) => problems.push(format!("{place}.sound: {problem}")),
        }
    }
    if manifest.clips.is_empty() {
        problems.push("clips: none given".to_owned());
    }
    clips
}

/// One clip's sound, read from its file.
fn clip_sound(
    section: &ClipSection,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<Sound, String> {
    let bytes =
        read(&section.sound).map_err(|error| format!("cannot be read ({})", error.kind()))?;
    let sound = read_wav(&bytes).map_err(|problem| problem.to_string())?;
    if sound.samples.is_empty() {
        return Err("holds no sample".to_owned());
    }
    Ok(sound)
}

/// A checked clip.
fn clip(section: &ClipSection, sound: Sound) -> Clip {
    Clip {
        name: section.name.clone(),
        language: section.language.clone(),
        said: section.said.clone(),
        sound,
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use crate::wav::write_wav;

    const MANIFEST: &str = r#"
[bench]
budget_ms = 5000

[[languages]]
code = "en"
decisive = ["left", "right", "not"]
equivalents = [["18", "eighteen"]]

[[clips]]
name = "door"
sound = "door.wav"
language = "en"
said = "the door is not locked"

[recognisers.local]
kind = "native"
worker = "worker"
arguments = ["--engine", "moonshine"]
sample_rate_hz = 16000

[recognisers.hosted]
kind = "http"
url = "https://speech.example"
model = "small"
key_env = "BENCH_KEY"
languages = ["en"]
"#;

    fn one_second(_path: &Path) -> std::io::Result<Vec<u8>> {
        Ok(write_wav(&Sound {
            samples: vec![0; 16_000],
            rate_hz: 16_000,
        }))
    }

    // covers: REQ-BENCH-001
    #[test]
    fn a_toml_manifest_is_read_and_checked() {
        let manifest = Manifest::parse(MANIFEST, Format::Toml).unwrap();
        assert_eq!(manifest.recognisers.len(), 2);
        let bench = Bench::check(&manifest, &one_second).unwrap();
        assert_eq!(bench.clips.len(), 1);
        assert_eq!(bench.clips[0].sound.duration_ms(), 1_000);
        assert_eq!(bench.budget_ms, 5_000);
        assert!(bench.languages["en"].is_decisive("not"));
    }

    // covers: REQ-BENCH-001
    #[test]
    fn a_json_manifest_means_the_same() {
        let json = r#"{ "languages": [{ "code": "en" }],
            "clips": [{ "name": "a", "sound": "a.wav", "language": "en", "said": "open" }] }"#;
        let manifest = Manifest::parse(json, Format::Json).unwrap();
        let bench = Bench::check(&manifest, &one_second).unwrap();
        assert_eq!(bench.budget_ms, BUDGET_DEFAULT_MS);
        assert_eq!(Format::of(Path::new("set.JSON")), Format::Json);
        assert_eq!(Format::of(Path::new("set.toml")), Format::Toml);
    }

    // covers: REQ-BENCH-001
    #[test]
    fn every_problem_is_named_at_once_without_a_transcript() {
        let json = r#"{ "languages": [{ "code": "en" }, { "code": "en" }],
            "clips": [
              { "name": "a", "sound": "a.wav", "language": "fr", "said": "secret words" },
              { "name": "a", "sound": "missing.wav", "language": "en", "said": "more" }
            ] }"#;
        let manifest = Manifest::parse(json, Format::Json).unwrap();
        let read = |path: &Path| {
            if path == Path::new("missing.wav") {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            } else {
                one_second(path)
            }
        };
        let problems = Bench::check(&manifest, &read).unwrap_err();
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems.iter().any(|p| p.starts_with("languages[1].code")));
        assert!(problems.iter().any(|p| p.starts_with("clips[0].language")));
        assert!(problems.iter().any(|p| p.starts_with("clips[1].name")));
        assert!(problems.iter().any(|p| p.starts_with("clips[1].sound")));
        assert!(!problems.join(" ").contains("secret"));
    }

    // covers: REQ-BENCH-001
    #[test]
    fn a_wrong_value_is_named_without_showing_it() {
        let toml = "[[languages]]\ncode = \"en\"\n[[clips]]\nname = \"a\"\nsound = \"a.wav\"\n\
                    language = \"en\"\nsaid = 7\n";
        let problem = Manifest::parse(toml, Format::Toml).unwrap_err();
        assert!(problem.starts_with("manifest, line"), "{problem}");
        let json = r#"{ "languages": [], "clips": [], "surprise": "hidden words" }"#;
        let problem = Manifest::parse(json, Format::Json).unwrap_err();
        assert!(
            problem.contains("surprise") && !problem.contains("hidden"),
            "{problem}"
        );
    }

    #[test]
    fn a_clip_shows_no_transcript() {
        let manifest = Manifest::parse(MANIFEST, Format::Toml).unwrap();
        let bench = Bench::check(&manifest, &one_second).unwrap();
        let shown = format!("{:?} {:?}", bench.clips[0], manifest.clips[0]);
        assert!(!shown.contains("locked"));
    }
}
