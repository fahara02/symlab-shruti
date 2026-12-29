//! Setu's providers as recognisers of the file: `kind = "scribe"`, `"deepgram"` and
//! `"openrouter"`, each with its key in an environment variable. Their names in the file are
//! the names a `setu` router orders them by.
//!
//! ```toml
//! [recognisers.scribe]
//! kind = "scribe"
//! key_env = "SCRIBE_KEY"
//!
//! [recognisers.scribe-or]
//! kind = "openrouter"
//! mode = "transcription"
//! model = "elevenlabs/scribe-v2"
//! key_env = "OPENROUTER_KEY"
//! ```

use serde::Deserialize;
use shruti_hear::{Recognise, Secret};
use shruti_setu::providers::openrouter::Mode;
use shruti_setu::providers::{
    DeepgramProvider, DeepgramSettings, OpenRouterProvider, OpenRouterSettings, ScribeProvider,
    ScribeSettings,
};

/// One provider's section (`scribe`, `deepgram` or `openrouter`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderSection {
    /// The environment variable holding the key.
    key_env: String,
    /// The model; the provider's own default when not given (needed for `openrouter`).
    model: Option<String>,
    /// `chat` or `transcription`, for `openrouter`.
    mode: Option<String>,
    /// Another address (a proxy, or a test server).
    address: Option<String>,
    /// The most key terms it is sent.
    keyterms_max: Option<usize>,
    /// Whether it reads live words.
    #[serde(default)]
    pub live: bool,
}

/// A provider, set up and not yet made.
#[derive(Clone, Debug)]
pub enum ProviderPlan {
    /// ElevenLabs Speech to Text.
    Scribe(Box<ScribeSettings>),
    /// Deepgram's pre-recorded transcription.
    Deepgram(Box<DeepgramSettings>),
    /// A model through OpenRouter.
    OpenRouter(Box<OpenRouterSettings>),
}

impl ProviderPlan {
    /// A recogniser for one dictation.
    #[must_use]
    pub fn make(&self) -> Box<dyn Recognise + Send> {
        match self {
            ProviderPlan::Scribe(settings) => Box::new(ScribeProvider::new((**settings).clone())),
            ProviderPlan::Deepgram(settings) => {
                Box::new(DeepgramProvider::new((**settings).clone()))
            }
            ProviderPlan::OpenRouter(settings) => {
                Box::new(OpenRouterProvider::new((**settings).clone()))
            }
        }
    }
}

/// The plan of a provider section of kind `kind`, named `name`, its key read from the
/// environment.
///
/// # Errors
///
/// A key that is not set, a bad model, mode or address; never the key itself.
pub fn plan(
    (kind, name): (&str, &str),
    section: &ProviderSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<ProviderPlan, String> {
    let variable = &section.key_env;
    let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
    let key = Secret::new(key).map_err(|why| format!("key_env: {why:?}"))?;
    match kind {
        "scribe" => scribe(name, section, key).map(|it| ProviderPlan::Scribe(Box::new(it))),
        "deepgram" => deepgram(name, section, key).map(|it| ProviderPlan::Deepgram(Box::new(it))),
        _ => openrouter(name, section, key).map(|it| ProviderPlan::OpenRouter(Box::new(it))),
    }
}

/// Scribe's settings.
fn scribe(name: &str, section: &ProviderSection, key: Secret) -> Result<ScribeSettings, String> {
    let shown = |field: &'static str| move |why| format!("{field}: {why:?}");
    let mut settings = ScribeSettings::new(key)
        .with_name(name)
        .map_err(shown("name"))?;
    if let Some(model) = &section.model {
        settings = settings.with_model(model).map_err(shown("model"))?;
    }
    if let Some(address) = &section.address {
        settings = settings.with_address(address).map_err(shown("address"))?;
    }
    if let Some(terms) = section.keyterms_max {
        settings = settings
            .with_keyterms_max(terms)
            .map_err(shown("keyterms_max"))?;
    }
    no_mode(section)?;
    Ok(settings)
}

/// Deepgram's settings.
fn deepgram(
    name: &str,
    section: &ProviderSection,
    key: Secret,
) -> Result<DeepgramSettings, String> {
    let shown = |field: &'static str| move |why| format!("{field}: {why:?}");
    let mut settings = DeepgramSettings::new(key)
        .with_name(name)
        .map_err(shown("name"))?;
    if let Some(model) = &section.model {
        settings = settings.with_model(model).map_err(shown("model"))?;
    }
    if let Some(address) = &section.address {
        settings = settings.with_address(address).map_err(shown("address"))?;
    }
    if let Some(terms) = section.keyterms_max {
        settings = settings.with_keyterms_max(terms);
    }
    no_mode(section)?;
    Ok(settings)
}

/// OpenRouter's settings.
fn openrouter(
    name: &str,
    section: &ProviderSection,
    key: Secret,
) -> Result<OpenRouterSettings, String> {
    let model = section
        .model
        .as_deref()
        .ok_or("model: which model to ask")?;
    let mode = match section.mode.as_deref() {
        Some("chat") => Mode::Chat,
        Some("transcription") => Mode::Transcription,
        _ => return Err("mode: \"chat\" or \"transcription\"".to_owned()),
    };
    let mut settings = OpenRouterSettings::new(name, model, mode, key)
        .map_err(|why| format!("model or name: {why:?}"))?;
    if let Some(address) = &section.address {
        settings = settings
            .with_address(address)
            .map_err(|why| format!("address: {why:?}"))?;
    }
    if let Some(terms) = section.keyterms_max {
        settings = settings.with_keyterms_max(terms);
    }
    Ok(settings)
}

/// Refuses `mode` where it means nothing.
fn no_mode(section: &ProviderSection) -> Result<(), String> {
    match section.mode {
        Some(_) => Err("mode: only for kind = \"openrouter\"".to_owned()),
        None => Ok(()),
    }
}
