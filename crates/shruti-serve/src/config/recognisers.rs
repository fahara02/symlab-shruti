//! The recognisers of the config file: each `[recognisers.<name>]` section checked into a plan,
//! not started, and the names the profiles give them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use shruti_hear::{HttpSettings, Secret};
use shruti_server::HubSettings;

use super::File;
use crate::worlds::MakerPlan;

/// One `[recognisers.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum RecogniserSection {
    Native {
        worker: PathBuf,
        #[serde(default)]
        arguments: Vec<String>,
        #[serde(default)]
        environment: BTreeMap<String, String>,
        start_seconds: Option<u64>,
        #[serde(default)]
        live: bool,
    },
    Http {
        url: String,
        model: String,
        key_env: Option<String>,
        #[serde(default)]
        allow_plain_http: bool,
        #[serde(default)]
        word_times: bool,
        #[serde(default)]
        live: bool,
    },
    /// Any server that takes a WAV file and answers JSON (`json_recogniser`).
    #[serde(rename = "http-json")]
    HttpJson(Box<crate::json_recogniser::HttpJsonSection>),
    /// ElevenLabs Speech to Text (`providers`).
    Scribe(Box<crate::providers::ProviderSection>),
    /// Deepgram's pre-recorded transcription (`providers`).
    Deepgram(Box<crate::providers::ProviderSection>),
    /// A model through OpenRouter (`providers`).
    #[serde(rename = "openrouter")]
    OpenRouter(Box<crate::providers::ProviderSection>),
    /// Setu's router over other recognisers of the file (`setu`).
    Setu(Box<crate::setu::SetuSection>),
    /// ElevenLabs Scribe Realtime, a streamer for the live pass only (`streamers`).
    #[serde(rename = "scribe-realtime")]
    ScribeRealtime(Box<crate::streamers::StreamerSection>),
    /// Soniox real-time recognition, a streamer for the live pass only (`streamers`).
    Soniox(Box<crate::streamers::StreamerSection>),
    Scripted {
        text: Option<String>,
        #[serde(default)]
        texts: Vec<String>,
        #[serde(default)]
        live: bool,
    },
}

impl RecogniserSection {
    /// Whether it is set to tell speakers apart (`diarize`, or `answer.word_speaker`).
    pub(crate) fn diarizes(&self) -> bool {
        match self {
            RecogniserSection::Scribe(section)
            | RecogniserSection::Deepgram(section)
            | RecogniserSection::OpenRouter(section) => section.diarizes(),
            RecogniserSection::HttpJson(section) => section.word_speaker().is_some(),
            RecogniserSection::Native { .. }
            | RecogniserSection::Http { .. }
            | RecogniserSection::Setu(_)
            | RecogniserSection::ScribeRealtime(_)
            | RecogniserSection::Soniox(_)
            | RecogniserSection::Scripted { .. } => false,
        }
    }
}

/// The recognisers, checked but not started.
pub(super) fn recognisers(
    sections: &BTreeMap<String, RecogniserSection>,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> BTreeMap<String, MakerPlan> {
    let mut plans = BTreeMap::new();
    let (routers, others): (Vec<_>, Vec<_>) = sections
        .iter()
        .partition(|(_name, section)| matches!(section, RecogniserSection::Setu(_)));
    for (name, section) in others {
        match recogniser((name, section), environment) {
            Ok(plan) => drop(plans.insert(name.clone(), plan)),
            Err(problem) => problems.push(format!("recognisers.{name}: {problem}")),
        }
    }
    for (name, section) in routers {
        if let RecogniserSection::Setu(setu) = section {
            match crate::setu::plan(setu, &plans) {
                Ok(plan) => {
                    drop(plans.insert(name.clone(), MakerPlan::Setu(Box::new(plan), setu.live)))
                }
                Err(problem) => problems.push(format!("recognisers.{name}: {problem}")),
            }
        }
    }
    let live = plans.values().filter(|plan| plan.live()).count();
    if live > 1 {
        problems.push("recognisers: at most one with live = true".to_owned());
    }
    plans
}

/// One recogniser.
fn recogniser(
    (name, section): (&str, &RecogniserSection),
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<MakerPlan, String> {
    let provider = |kind: &str, provider: &crate::providers::ProviderSection| {
        crate::providers::plan((kind, name), provider, environment)
            .map(|plan| MakerPlan::Provider(Box::new(plan), provider.live))
    };
    let streamer = |kind: &str, streamer: &crate::streamers::StreamerSection| {
        crate::streamers::plan(kind, streamer, environment)
            .map(|plan| MakerPlan::Streamer(Box::new(plan)))
    };
    match section {
        RecogniserSection::Scribe(section) => provider("scribe", section),
        RecogniserSection::Deepgram(section) => provider("deepgram", section),
        RecogniserSection::OpenRouter(section) => provider("openrouter", section),
        RecogniserSection::ScribeRealtime(section) => streamer("scribe-realtime", section),
        RecogniserSection::Soniox(section) => streamer("soniox", section),
        RecogniserSection::Native { .. } => native_recogniser(section),
        RecogniserSection::Http { .. } => http_recogniser(section, environment),
        RecogniserSection::HttpJson(json) => crate::json_recogniser::plan(json, environment),
        RecogniserSection::Setu(_) => Err("a router is made after the others".to_owned()),
        RecogniserSection::Scripted { text, texts, live } => {
            let lines: Vec<String> = text.iter().chain(texts).cloned().collect();
            if lines.is_empty() {
                return Err("text or texts: what it hears".to_owned());
            }
            Ok(MakerPlan::Scripted(lines, *live))
        }
    }
}

/// A native recogniser: its worker must be a program.
fn native_recogniser(section: &RecogniserSection) -> Result<MakerPlan, String> {
    let RecogniserSection::Native {
        worker,
        arguments,
        environment,
        start_seconds,
        live,
    } = section
    else {
        return Err("not a native recogniser".to_owned());
    };
    if !worker.is_file() {
        return Err("worker: no such program".to_owned());
    }
    let start = start_seconds.map(Duration::from_secs);
    let parts = (
        worker.clone(),
        arguments.clone(),
        environment.clone(),
        start,
    );
    Ok(MakerPlan::native(parts, *live))
}

/// An HTTP recogniser, checked by making it once.
fn http_recogniser(
    section: &RecogniserSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<MakerPlan, String> {
    let RecogniserSection::Http {
        url,
        model,
        key_env,
        allow_plain_http,
        word_times,
        live,
    } = section
    else {
        return Err("not an HTTP recogniser".to_owned());
    };
    let settings = HttpSettings::new(url, model).map_err(|why| format!("{why:?}"))?;
    let mut settings = settings
        .allow_plain_http(*allow_plain_http)
        .with_word_times(*word_times);
    if let Some(variable) = key_env {
        let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
        let key = Secret::new(key).map_err(|why| format!("key_env: {why:?}"))?;
        settings = settings.with_key(key);
    }
    let _usable =
        shruti_hear::HttpRecogniser::new(settings.clone()).map_err(|why| format!("{why:?}"))?;
    Ok(MakerPlan::Http(settings, *live))
}

/// Every recogniser a profile names is configured, and hears parts (a streamer does not).
pub(super) fn check_names(file: &File, hub: &HubSettings, problems: &mut Vec<String>) {
    for (name, profile) in &hub.profiles {
        let settings = profile.settings();
        let named = (0..=u16::MAX)
            .map_while(|number| settings.recogniser(shruti_core::RecogniserNo(number)));
        for recogniser in named {
            let wanted = recogniser.name();
            let section = file.recognisers.get(wanted);
            let streamer = matches!(
                section,
                Some(RecogniserSection::ScribeRealtime(_) | RecogniserSection::Soniox(_))
            );
            if section.is_none() {
                problems.push(format!(
                    "profiles.{name}: no recogniser {wanted} is configured"
                ));
            } else if streamer {
                problems.push(format!(
                    "profiles.{name}: {wanted} is a streamer, for live words only"
                ));
            }
        }
    }
}
