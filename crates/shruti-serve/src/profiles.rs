//! The profiles of the config file: each one's settings (the JSON settings of
//! `docs/javascript.md`, written in TOML), the description of its fields for a placer, and its
//! placer. The rule placer works on this computer; an AI placer sends the dictation's heard
//! words to the model's provider, so it is used only when the config names one.

use std::collections::BTreeMap;

use serde::Deserialize;
use shruti_core::{FieldDraft, Settings, SettingsDraft};
use shruti_hear::HearUnvoiced;
use shruti_place::{Description, DescriptionDraft, FieldDescription};
use shruti_server::Profile;

/// One `[profiles.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileSection {
    settings: toml::Table,
    placer: Option<PlacerSection>,
    fields: Option<Vec<FieldSection>>,
    forward_sound: Option<ForwardSection>,
}

/// `forward_sound = { url, timeout_ms, token_env }`: each heard part's sound to the host.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ForwardSection {
    url: String,
    timeout_ms: Option<u64>,
    token_env: Option<String>,
}

/// `placer = "rules"` or `placer = { ai = …, … }`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum PlacerSection {
    Named(String),
    #[cfg(feature = "ai-placers")]
    Ai(AiSection),
    #[cfg(not(feature = "ai-placers"))]
    Ai(toml::Table),
}

/// `placer = { ai = "anthropic" | "openai", base_url, model, key_env, fallback = "rules" }`.
#[cfg(feature = "ai-placers")]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AiSection {
    ai: String,
    base_url: Option<String>,
    model: Option<String>,
    key_env: Option<String>,
    fallback: Option<String>,
    #[serde(default)]
    allow_plain_http: bool,
}

/// One `[[profiles.<name>.fields]]`: how a field is said, for the placer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldSection {
    id: String,
    title: Option<String>,
    #[serde(default)]
    other_names: Vec<String>,
    #[serde(default)]
    terms: Vec<String>,
}

/// The provider of an AI placer.
#[cfg(feature = "ai-placers")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    /// Claude, through the Messages API.
    Anthropic,
    /// Any OpenAI-compatible chat completions server.
    OpenAi,
}

/// An AI placer, checked, not started.
#[cfg(feature = "ai-placers")]
#[derive(Clone, Debug)]
pub struct AiPlan {
    /// The provider.
    pub provider: Provider,
    /// Where and which model, with the key.
    pub settings: shruti_place_ai::ModelSettings,
    /// The rule placer takes over when the model fails.
    pub fallback_rules: bool,
}

/// How a profile's dictations are placed.
#[derive(Clone, Debug)]
pub enum PlacerPlan {
    /// By rules, on this computer.
    Rules,
    /// By a model: heard words leave this computer.
    #[cfg(feature = "ai-placers")]
    Ai(AiPlan),
}

/// A checked profile.
#[derive(Clone, Debug)]
pub struct ProfilePlan {
    /// Its name.
    pub name: String,
    /// Its checked settings.
    pub settings: Settings,
    /// Its fields, described for a placer.
    pub description: Description,
    /// Its placer; `None` when its settings ask for no placement.
    pub placer: Option<PlacerPlan>,
    /// Where its parts' sound goes, when the host asked for it.
    pub forward: Option<crate::forward::ForwardPlan>,
    /// Whether a part the client heard no voice in is sent to a recogniser (with no word list)
    /// or ends as silence unheard: its settings' `hearUnvoiced`, `"ask"` (the default) or
    /// `"skip"`.
    pub hear_unvoiced: HearUnvoiced,
}

/// Checks every profile; the hub's profiles and the plans of their placers.
pub(crate) fn profiles(
    sections: &BTreeMap<String, ProfileSection>,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> (BTreeMap<String, Profile>, Vec<ProfilePlan>) {
    let mut hub = BTreeMap::new();
    let mut plans = Vec::new();
    for (name, section) in sections {
        match profile(name, section, environment) {
            Ok((checked, plan)) => {
                let _none = hub.insert(name.clone(), checked);
                plans.push(plan);
            }
            Err(found) => problems.extend(
                found
                    .into_iter()
                    .map(|problem| format!("profiles.{name}.{problem}")),
            ),
        }
    }
    (hub, plans)
}

/// One profile.
fn profile(
    name: &str,
    section: &ProfileSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<(Profile, ProfilePlan), Vec<String>> {
    let (draft, hear_unvoiced) = settings_draft(&section.settings)?;
    let checked = Profile::from_draft(&draft).map_err(|found| {
        let json = shruti_json::problems_json(&found);
        let messages = json.as_array().into_iter().flatten();
        messages
            .filter_map(|problem| problem.get("message").and_then(|message| message.as_str()))
            .map(|message| format!("settings: {message}"))
            .collect::<Vec<String>>()
    })?;
    let settings = checked.settings().clone();
    let described = match &section.fields {
        Some(fields) => described(fields),
        None => from_layout(&draft),
    };
    let description = Description::check(&described, &settings)
        .map_err(|found| vec![format!("fields: {found:?}")])?;
    let placer = placer(section.placer.as_ref(), settings.placement(), environment)
        .map_err(|problem| vec![format!("placer: {problem}")])?;
    let forward = forward_of(section, environment)?;
    let plan = ProfilePlan {
        name: name.to_owned(),
        settings,
        description,
        placer,
        forward,
        hear_unvoiced,
    };
    Ok((checked, plan))
}

/// Where a profile's sound goes, if it says.
fn forward_of(
    section: &ProfileSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<crate::forward::ForwardPlan>, Vec<String>> {
    section
        .forward_sound
        .as_ref()
        .map(|forward| forward_plan(forward, environment))
        .transpose()
        .map_err(|problem| vec![format!("forward_sound: {problem}")])
}

/// Where a profile's sound goes.
fn forward_plan(
    section: &ForwardSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<crate::forward::ForwardPlan, String> {
    if !(section.url.starts_with("http://") || section.url.starts_with("https://")) {
        return Err("url: expected an http:// or https:// address".to_owned());
    }
    let timeout_ms = section.timeout_ms.unwrap_or(5_000);
    if !(100..=60_000).contains(&timeout_ms) {
        return Err("timeout_ms: expected 100 to 60000".to_owned());
    }
    let token = match &section.token_env {
        None => None,
        Some(name) => {
            Some(environment(name).ok_or_else(|| format!("token_env: {name} is not set"))?)
        }
    };
    Ok(crate::forward::ForwardPlan {
        url: section.url.clone(),
        timeout: std::time::Duration::from_millis(timeout_ms),
        token,
    })
}

/// The settings table, read as the JSON settings, and its `hearUnvoiced`: the hub's, taken off
/// before the core's settings are read.
fn settings_draft(table: &toml::Table) -> Result<(SettingsDraft, HearUnvoiced), Vec<String>> {
    let mut table = table.clone();
    let hear_unvoiced = match table.remove("hearUnvoiced") {
        None => HearUnvoiced::Ask,
        Some(toml::Value::String(name)) if name == "ask" => HearUnvoiced::Ask,
        Some(toml::Value::String(name)) if name == "skip" => HearUnvoiced::Skip,
        Some(_) => {
            return Err(vec![
                "settings.hearUnvoiced: expected \"ask\" or \"skip\"".to_owned(),
            ]);
        }
    };
    let value = serde_json::to_value(&table)
        .map_err(|_odd| vec!["settings: not plain values".to_owned()])?;
    let draft = shruti_json::read_settings(&value, "settings")
        .map_err(|problem| vec![problem.to_string()])?;
    Ok((draft, hear_unvoiced))
}

/// Fields as the config describes them.
fn described(fields: &[FieldSection]) -> DescriptionDraft {
    let fields = fields.iter().map(|field| FieldDescription {
        id: field.id.clone(),
        title: field.title.clone().unwrap_or_else(|| title_of(&field.id)),
        other_names: field.other_names.clone(),
        terms: field.terms.clone(),
    });
    DescriptionDraft {
        fields: fields.collect(),
    }
}

/// Every field of the layout that takes words, titled by its id, named by its names, with its
/// words as terms. Fields hold fields: they are walked with a list, never by recursion.
fn from_layout(draft: &SettingsDraft) -> DescriptionDraft {
    let mut pending: Vec<&FieldDraft> = draft.layout.fields.iter().rev().collect();
    let mut fields = Vec::new();
    while let Some(field) = pending.pop() {
        if field.fields.is_empty() {
            fields.push(FieldDescription {
                id: field.id.clone(),
                title: title_of(&field.id),
                other_names: field
                    .names
                    .iter()
                    .map(|(_language, name)| name.clone())
                    .collect(),
                terms: field.words.clone(),
            });
        }
        pending.extend(field.fields.iter().rev());
    }
    DescriptionDraft { fields }
}

/// A heading from an id: `pump_status` is said "pump status".
fn title_of(id: &str) -> String {
    id.replace(['_', '-'], " ")
}

/// The placer a profile asks for; the rule placer when its settings place and it names none.
fn placer(
    section: Option<&PlacerSection>,
    places: bool,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<PlacerPlan>, String> {
    match section {
        None if places => Ok(Some(PlacerPlan::Rules)),
        None => Ok(None),
        Some(PlacerSection::Named(name)) if name == "rules" => Ok(Some(PlacerPlan::Rules)),
        Some(PlacerSection::Named(_)) => Err("expected \"rules\" or { ai = … }".to_owned()),
        Some(PlacerSection::Ai(ai)) => ai_placer(ai, environment).map(Some),
    }
}

/// An AI placer, checked by making its model once.
#[cfg(feature = "ai-placers")]
fn ai_placer(
    section: &AiSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<PlacerPlan, String> {
    use shruti_place_ai::{
        ANTHROPIC_ADDRESS, ANTHROPIC_MODEL_DEFAULT, ANTHROPIC_PATH, CHAT_COMPLETIONS_PATH,
        ModelSettings, Secret,
    };
    let (provider, path) = match section.ai.as_str() {
        "anthropic" => (Provider::Anthropic, ANTHROPIC_PATH),
        "openai" => (Provider::OpenAi, CHAT_COMPLETIONS_PATH),
        _ => return Err("ai: expected \"anthropic\" or \"openai\"".to_owned()),
    };
    let address = match (provider, &section.base_url) {
        (_, Some(address)) => address.as_str(),
        (Provider::Anthropic, None) => ANTHROPIC_ADDRESS,
        (Provider::OpenAi, None) => return Err("base_url: needed for openai".to_owned()),
    };
    let model = match (provider, &section.model) {
        (_, Some(model)) => model.as_str(),
        (Provider::Anthropic, None) => ANTHROPIC_MODEL_DEFAULT,
        (Provider::OpenAi, None) => return Err("model: needed for openai".to_owned()),
    };
    let mut settings = ModelSettings::new(address, path, model)
        .map_err(|why| format!("{why:?}"))?
        .allow_plain_http(section.allow_plain_http);
    if let Some(variable) = &section.key_env {
        let key = environment(variable).ok_or(format!("key_env: {variable} is not set"))?;
        let key = Secret::new(key).map_err(|why| format!("key_env: {why:?}"))?;
        settings = settings.with_key(key);
    }
    let fallback_rules = match section.fallback.as_deref() {
        None => false,
        Some("rules") => true,
        Some(_) => return Err("fallback: expected \"rules\"".to_owned()),
    };
    let plan = AiPlan {
        provider,
        settings,
        fallback_rules,
    };
    let _usable =
        crate::placers::ai_place(&plan, Description::default()).ok_or("the model is not usable")?;
    Ok(PlacerPlan::Ai(plan))
}

/// Without the `ai-placers` feature there is no AI placer.
#[cfg(not(feature = "ai-placers"))]
fn ai_placer(
    _section: &toml::Table,
    _environment: &dyn Fn(&str) -> Option<String>,
) -> Result<PlacerPlan, String> {
    Err("this build has no AI placers (cargo feature ai-placers)".to_owned())
}

/// What the start log says of the placers: whether heard words leave this computer.
#[must_use]
pub fn text_leaves(plans: &[ProfilePlan]) -> bool {
    plans.iter().any(|plan| {
        plan.placer
            .as_ref()
            .is_some_and(|placer| !matches!(placer, PlacerPlan::Rules))
    })
}
