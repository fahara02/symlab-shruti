//! The recognisers a bench compares: an [`Entrant`] is a named recogniser with the rate it
//! takes, its budget and its languages. [`plans`] makes them from a manifest's sections; a host
//! or a test may make its own with [`Entrant::new`]. This module reads no environment: the
//! binary gives the lookup for keys.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

use shruti_hear::{HttpRecogniser, HttpSettings, Recognise, Secret};
use shruti_native::{NativeRecogniser, Supervision, WorkerCommand};

use crate::manifest::{Bench, Common, Manifest, RecogniserSection};
use crate::wav::{RATE_MAX_HZ, RATE_MIN_HZ};

/// The rate a recogniser takes when its section names none.
pub const RATE_DEFAULT_HZ: u32 = 16_000;
/// The time a native worker has to load its model when its section names none.
pub const START_DEFAULT_SECONDS: u64 = 120;

/// One recogniser in the bench.
pub struct Entrant {
    /// Its name, for the report.
    pub name: String,
    /// The rate it takes; clips are changed to it.
    pub rate_hz: u32,
    /// The time each hearing has.
    pub budget_ms: u64,
    /// The languages it is tried on; all when none.
    pub languages: Option<BTreeSet<String>>,
    /// The recogniser.
    pub recogniser: Box<dyn Recognise>,
}

impl Entrant {
    /// A recogniser at 16000 hertz with this budget, tried on every language.
    #[must_use]
    pub fn new(name: &str, budget_ms: u64, recogniser: Box<dyn Recognise>) -> Entrant {
        Entrant {
            name: name.to_owned(),
            rate_hz: RATE_DEFAULT_HZ,
            budget_ms,
            languages: None,
            recogniser,
        }
    }

    /// True when it is tried on this language.
    #[must_use]
    pub fn serves(&self, code: &str) -> bool {
        self.languages
            .as_ref()
            .is_none_or(|languages| languages.contains(code))
    }
}

impl fmt::Debug for Entrant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Entrant")
            .field("name", &self.name)
            .field("rate_hz", &self.rate_hz)
            .field("budget_ms", &self.budget_ms)
            .field("languages", &self.languages)
            .finish_non_exhaustive()
    }
}

/// A recogniser of the manifest, checked but not started.
pub struct EntrantPlan {
    /// Its name.
    name: String,
    /// Its rate, budget and languages.
    rate_hz: u32,
    /// The time each hearing has.
    budget_ms: u64,
    /// The languages it is tried on.
    languages: Option<BTreeSet<String>>,
    /// How it is made.
    kind: Kind,
}

/// How a planned recogniser is made.
enum Kind {
    /// A worker to start, and the time it has to load its model.
    Native(WorkerCommand, Duration),
    /// An HTTP recogniser, ready.
    Http(Box<HttpRecogniser>),
}

impl EntrantPlan {
    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Starts it. A native worker is started and waited for until it has loaded its model, so
    /// loading is not counted as hearing; one that does not come up fails each hearing as
    /// unavailable, and the report shows it.
    #[must_use]
    pub fn start(self) -> Entrant {
        let recogniser: Box<dyn Recognise> = match self.kind {
            Kind::Native(command, start_budget) => {
                let supervision = Supervision {
                    start_budget,
                    ..Supervision::default()
                };
                let mut native = NativeRecogniser::start(command, supervision);
                let _ready_or_reported_later = native.wait_ready(start_budget);
                Box::new(native)
            }
            Kind::Http(http) => http,
        };
        Entrant {
            name: self.name,
            rate_hz: self.rate_hz,
            budget_ms: self.budget_ms,
            languages: self.languages,
            recogniser,
        }
    }
}

impl fmt::Debug for EntrantPlan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EntrantPlan")
            .field("name", &self.name)
            .field("rate_hz", &self.rate_hz)
            .finish_non_exhaustive()
    }
}

/// Checks the manifest's recognisers against its checked bench. `environment` gives the value
/// of an environment variable a section names for its key.
///
/// # Errors
///
/// Every problem found, each named by its place; never a key.
pub fn plans(
    manifest: &Manifest,
    bench: &Bench,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<EntrantPlan>, Vec<String>> {
    let mut plans = Vec::with_capacity(manifest.recognisers.len());
    let mut problems = Vec::new();
    for (name, section) in &manifest.recognisers {
        match plan(name, section, bench, environment) {
            Ok(plan) => plans.push(plan),
            Err(found) => problems.extend(
                found
                    .into_iter()
                    .map(|problem| format!("recognisers.{name}: {problem}")),
            ),
        }
    }
    if manifest.recognisers.is_empty() {
        problems.push("recognisers: none given".to_owned());
    }
    if problems.is_empty() {
        Ok(plans)
    } else {
        Err(problems)
    }
}

/// One recogniser's plan.
fn plan(
    name: &str,
    section: &RecogniserSection,
    bench: &Bench,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<EntrantPlan, Vec<String>> {
    let common = section.common();
    let kind = kind(section, environment);
    let checked = check_common(&common, bench);
    match (kind, checked) {
        (Ok(kind), Ok((rate_hz, budget_ms, languages))) => Ok(EntrantPlan {
            name: name.to_owned(),
            rate_hz,
            budget_ms,
            languages,
            kind,
        }),
        (kind, checked) => Err([kind.err(), checked.err()]
            .into_iter()
            .flatten()
            .flatten()
            .collect()),
    }
}

/// The rate, budget and languages of a section, checked.
type Checked = (u32, u64, Option<BTreeSet<String>>);

/// Checks the settings every kind has.
fn check_common(common: &Common, bench: &Bench) -> Result<Checked, Vec<String>> {
    let mut problems = Vec::new();
    let rate_hz = common.sample_rate_hz.unwrap_or(RATE_DEFAULT_HZ);
    if !(RATE_MIN_HZ..=RATE_MAX_HZ).contains(&rate_hz) {
        problems.push("sample_rate_hz: out of range".to_owned());
    }
    let budget_ms = common.budget_ms.unwrap_or(bench.budget_ms);
    if budget_ms == 0 {
        problems.push("budget_ms: must be above 0".to_owned());
    }
    let languages: Option<BTreeSet<String>> = common
        .languages
        .as_ref()
        .map(|codes| codes.iter().cloned().collect());
    let unknown = languages
        .iter()
        .flatten()
        .any(|code| !bench.languages.contains_key(code));
    if unknown {
        problems.push("languages: names a language the manifest does not have".to_owned());
    }
    if problems.is_empty() {
        Ok((rate_hz, budget_ms, languages))
    } else {
        Err(problems)
    }
}

/// How the section's recogniser is made.
fn kind(
    section: &RecogniserSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<Kind, Vec<String>> {
    match section {
        RecogniserSection::Native {
            worker,
            arguments,
            environment: variables,
            start_seconds,
            ..
        } => {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let mut command = WorkerCommand::new(worker, &arguments);
            command.environment = variables_of(variables);
            let start = start_seconds.unwrap_or(START_DEFAULT_SECONDS);
            Ok(Kind::Native(command, Duration::from_secs(start)))
        }
        RecogniserSection::Http {
            url,
            model,
            key_env,
            allow_plain_http,
            ..
        } => http(
            (url, model),
            key_env.as_deref(),
            *allow_plain_http,
            environment,
        )
        .map(|http| Kind::Http(Box::new(http)))
        .map_err(|problem| vec![problem]),
    }
}

/// The environment of a worker.
fn variables_of(variables: &BTreeMap<String, String>) -> Vec<(OsString, OsString)> {
    variables
        .iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .collect()
}

/// An HTTP recogniser at an address with a model, its key from the environment variable the
/// section names.
fn http(
    (url, model): (&str, &str),
    key_env: Option<&str>,
    allow_plain_http: bool,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<HttpRecogniser, String> {
    let settings = HttpSettings::new(url, model).map_err(|why| format!("url or model: {why:?}"))?;
    let mut settings = settings.allow_plain_http(allow_plain_http);
    if let Some(variable) = key_env {
        let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
        let key = Secret::new(key).map_err(|why| format!("key_env: {why:?}"))?;
        settings = settings.with_key(key);
    }
    HttpRecogniser::new(settings).map_err(|why| format!("{why:?}"))
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use crate::manifest::Format;
    use crate::wav::{Sound, write_wav};
    use std::path::Path;

    const MANIFEST: &str = r#"
[[languages]]
code = "en"
[[clips]]
name = "a"
sound = "a.wav"
language = "en"
said = "open"
[recognisers.local]
kind = "native"
worker = "worker"
sample_rate_hz = 8000
budget_ms = 900
[recognisers.hosted]
kind = "http"
url = "https://speech.example"
model = "small"
key_env = "BENCH_KEY"
"#;

    fn bench(manifest: &Manifest) -> Bench {
        let read = |_: &Path| {
            Ok(write_wav(&Sound {
                samples: vec![1; 160],
                rate_hz: 16_000,
            }))
        };
        Bench::check(manifest, &read).unwrap()
    }

    // covers: REQ-BENCH-006
    #[test]
    fn recognisers_are_planned_with_the_key_from_the_lookup() {
        let manifest = Manifest::parse(MANIFEST, Format::Toml).unwrap();
        let lookup = |name: &str| (name == "BENCH_KEY").then(|| "sk-test-value".to_owned());
        let plans = plans(&manifest, &bench(&manifest), &lookup).unwrap();
        let names: Vec<&str> = plans.iter().map(EntrantPlan::name).collect();
        assert_eq!(names, ["hosted", "local"]);
        assert_eq!((plans[1].rate_hz, plans[1].budget_ms), (8_000, 900));
        assert!(!format!("{plans:?}").contains("sk-test-value"));
    }

    // covers: REQ-BENCH-006
    #[test]
    fn a_missing_key_and_bad_settings_are_named_together() {
        let text = MANIFEST.replace("budget_ms = 900", "budget_ms = 0\nlanguages = [\"fr\"]");
        let manifest = Manifest::parse(&text, Format::Toml).unwrap();
        let problems = plans(&manifest, &bench(&manifest), &|_| None).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems.contains(&"recognisers.hosted: key_env: BENCH_KEY is not set".to_owned()));
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("recognisers.local: budget_ms"))
        );
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("recognisers.local: languages"))
        );
    }

    #[test]
    fn an_entrant_serves_its_languages_only() {
        let recogniser = shruti_hear::fakes::ScriptedRecogniser::new(Vec::new());
        let mut entrant = Entrant::new("fake", 1_000, Box::new(recogniser));
        assert!(entrant.serves("en"));
        entrant.languages = Some(BTreeSet::from(["bn".to_owned()]));
        assert!(!entrant.serves("en"));
        assert!(entrant.serves("bn"));
    }
}
