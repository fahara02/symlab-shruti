//! Setu's providers as recognisers of the file: `kind = "scribe"`, `"deepgram"` and
//! `"openrouter"`, each with its key in an environment variable. Their names in the file are
//! the names a `setu` router orders them by.
//!
//! ```toml
//! [recognisers.scribe]
//! kind = "scribe"
//! key_env = "SCRIBE_KEY"
//! accepts = ["pcm16", "ogg-opus"]      # the default for scribe and deepgram
//!
//! [recognisers.deepgram]
//! kind = "deepgram"
//! key_env = "DEEPGRAM_KEY"
//! diarize = true                       # off by default; for the speakers of [kantha]
//! diarize_model = "latest"             # deepgram only: its diarization model, "latest" default
//!
//! [recognisers.scribe-or]
//! kind = "openrouter"
//! mode = "transcription"
//! model = "elevenlabs/scribe-v2"
//! key_env = "OPENROUTER_KEY"
//! ```

use serde::Deserialize;
use shruti_hear::{Recognise, Secret, SoundFormat};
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
    /// The sound formats it is sent (`"pcm16"`, `"ogg-opus"`); its documented ones by default.
    accepts: Option<Vec<String>>,
    /// Whether it tells speakers apart (`scribe`: `diarize=true`; `deepgram`: `diarize_model`),
    /// its speaker of each word passed through as speaker turns. Off unless set.
    #[serde(default)]
    diarize: bool,
    /// Deepgram's diarization model when `diarize` is on; `latest` when not given.
    diarize_model: Option<String>,
    /// Whether it reads live words.
    #[serde(default)]
    pub live: bool,
}

impl ProviderSection {
    /// Whether it is set to tell speakers apart.
    #[must_use]
    pub const fn diarizes(&self) -> bool {
        self.diarize
    }
}

/// Deepgram's diarization model when the file names none.
const DIARIZE_MODEL_DEFAULT: &str = "latest";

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
    if let Some(accepts) = accepts(section, true)? {
        settings = settings.with_accepts(&accepts);
    }
    no_mode(section)?;
    if section.diarize_model.is_some() {
        return Err("diarize_model: only for kind = \"deepgram\"".to_owned());
    }
    Ok(settings.with_diarize(section.diarize))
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
    if let Some(accepts) = accepts(section, true)? {
        settings = settings.with_accepts(&accepts);
    }
    no_mode(section)?;
    match (section.diarize, section.diarize_model.as_deref()) {
        (true, model) => settings
            .with_diarize_model(model.unwrap_or(DIARIZE_MODEL_DEFAULT))
            .map_err(shown("diarize_model")),
        (false, Some(_)) => Err("diarize_model: only with diarize = true".to_owned()),
        (false, None) => Ok(settings),
    }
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
    let _pcm_only = accepts(section, false)?;
    if section.diarize || section.diarize_model.is_some() {
        return Err("diarize: not for kind = \"openrouter\"".to_owned());
    }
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

/// The formats of `accepts`, when given: known ids, PCM among them, and Opus in Ogg only for an
/// endpoint whose documentation lists it (`ogg`; `docs/sankshep-providers.md`).
fn accepts(section: &ProviderSection, ogg: bool) -> Result<Option<Vec<SoundFormat>>, String> {
    let Some(ids) = &section.accepts else {
        return Ok(None);
    };
    let formats = ids
        .iter()
        .map(|id| {
            SoundFormat::from_id(id)
                .ok_or_else(|| format!("accepts: {id:?} is not \"pcm16\" or \"ogg-opus\""))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !formats.contains(&SoundFormat::Pcm16) {
        return Err("accepts: must hold \"pcm16\"".to_owned());
    }
    if !ogg && formats.contains(&SoundFormat::OggOpus) {
        return Err("accepts: this endpoint's documentation lists no Ogg Opus".to_owned());
    }
    Ok(Some(formats))
}

/// Refuses `mode` where it means nothing.
fn no_mode(section: &ProviderSection) -> Result<(), String> {
    match section.mode {
        Some(_) => Err("mode: only for kind = \"openrouter\"".to_owned()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(kind: &str, extra: &str) -> Result<ProviderPlan, String> {
        let text = format!("key_env = \"K\"\n{extra}");
        let section: ProviderSection = toml::from_str(&text).unwrap();
        let key = |_: &str| Some("key-of-the-test-0123".to_owned());
        plan((kind, "p"), &section, &key)
    }

    // covers: REQ-SANKSHEP-009
    #[test]
    fn accepts_defaults_to_the_documented_formats_and_refuses_what_the_docs_do_not_list() {
        let both = [SoundFormat::Pcm16, SoundFormat::OggOpus];
        let Ok(ProviderPlan::Scribe(scribe)) = planned("scribe", "") else {
            panic!("no scribe");
        };
        assert_eq!(scribe.accepts(), &both);
        let pcm = "accepts = [\"pcm16\"]";
        let Ok(ProviderPlan::Deepgram(deepgram)) = planned("deepgram", pcm) else {
            panic!("no deepgram");
        };
        assert_eq!(deepgram.accepts(), &[SoundFormat::Pcm16]);
        let routed = "mode = \"chat\"\nmodel = \"vendor/m\"\naccepts = [\"pcm16\", \"ogg-opus\"]";
        assert!(
            planned("openrouter", routed)
                .unwrap_err()
                .contains("Ogg Opus")
        );
        let no_pcm = planned("scribe", "accepts = [\"ogg-opus\"]");
        assert!(no_pcm.unwrap_err().contains("pcm16"));
        assert!(planned("scribe", "accepts = [\"opus\"]").is_err());
    }

    // covers: REQ-SPEAKERS-002, REQ-SPEAKERS-003
    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn diarization_is_off_unless_set_per_recogniser() {
        let Ok(ProviderPlan::Scribe(scribe)) = planned("scribe", "") else {
            panic!("no scribe");
        };
        assert!(!scribe.diarize());
        let Ok(ProviderPlan::Scribe(scribe)) = planned("scribe", "diarize = true") else {
            panic!("no scribe");
        };
        assert!(scribe.diarize());
        let Ok(ProviderPlan::Deepgram(deepgram)) = planned("deepgram", "") else {
            panic!("no deepgram");
        };
        assert_eq!(deepgram.diarize_model(), None);
        let Ok(ProviderPlan::Deepgram(deepgram)) = planned("deepgram", "diarize = true") else {
            panic!("no deepgram");
        };
        assert_eq!(deepgram.diarize_model(), Some("latest"));
        let chosen = "diarize = true\ndiarize_model = \"v2\"";
        let Ok(ProviderPlan::Deepgram(deepgram)) = planned("deepgram", chosen) else {
            panic!("no deepgram");
        };
        assert_eq!(deepgram.diarize_model(), Some("v2"));
        let alone = planned("deepgram", "diarize_model = \"v2\"");
        assert!(alone.unwrap_err().contains("only with diarize"));
        assert!(planned("scribe", "diarize_model = \"v2\"").is_err());
        let routed = "mode = \"chat\"\nmodel = \"vendor/m\"\ndiarize = true";
        assert!(
            planned("openrouter", routed)
                .unwrap_err()
                .contains("diarize")
        );
    }
}
