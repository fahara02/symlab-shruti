//! The config file of the `shruti-server` binary, in TOML (`docs/server.md`): where to listen
//! (with TLS or not), the hub's limits, the journal, who may do what, the recognisers, and the
//! profiles a client may open. [`check`] reads it and checks everything it can without starting
//! anything, and names every problem at once. Secrets are never in the file: it names the
//! environment variables that hold them, and the binary reads those through the lookup it gives
//! [`check`]; this library reads no environment itself.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use shruti_hear::{HttpSettings, Secret};
use shruti_server::{HubSettings, Role};

use crate::access::Access;
use crate::listen::ListenSettings;
use crate::metrics::Metrics;
use crate::profiles::{self, ProfilePlan, ProfileSection};
use crate::served::TransportLimits;
use crate::worlds::{ConfigWorlds, Maker, MakerPlan};

/// The file as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    server: ServerSection,
    #[serde(default)]
    hub: HubSection,
    #[serde(default)]
    journal: JournalSection,
    #[serde(default)]
    authorise: AuthoriseSection,
    #[serde(default)]
    recognisers: BTreeMap<String, RecogniserSection>,
    #[serde(default)]
    profiles: BTreeMap<String, ProfileSection>,
    admin: Option<AdminSection>,
}

/// `[admin]`: the host's listener (`docs/host-api.md`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminSection {
    listen: String,
    allowed_from: Vec<String>,
    token_env: String,
    commit_hold_seconds: Option<u64>,
}

/// `[server]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServerSection {
    pub(crate) listen: Vec<ListenSection>,
    pub(crate) shutdown_seconds: Option<u64>,
    pub(crate) hello_seconds: Option<u64>,
    pub(crate) send_seconds: Option<u64>,
    pub(crate) message_bytes_max: Option<usize>,
    pub(crate) channel_messages_max: Option<usize>,
    pub(crate) http_sessions_max: Option<usize>,
    pub(crate) http_idle_seconds: Option<u64>,
    pub(crate) connections_max: Option<usize>,
    pub(crate) handshake_seconds: Option<u64>,
    pub(crate) blocking_threads_max: Option<usize>,
    pub(crate) metrics_address: Option<String>,
    pub(crate) console: Option<bool>,
    pub(crate) allowed_origins: Option<Vec<String>>,
    pub(crate) idle_seconds: Option<u64>,
    pub(crate) connections_per_peer_max: Option<usize>,
    pub(crate) websocket_ping_seconds: Option<u64>,
}

/// One `[[server.listen]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListenSection {
    pub(crate) address: String,
    pub(crate) certificate: Option<PathBuf>,
    pub(crate) key: Option<PathBuf>,
}

/// `[hub]`: every value optional, with the hub's defaults.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HubSection {
    dictations_max: Option<u64>,
    kept_sound_ms_total_max: Option<u64>,
    sessions_max: Option<u64>,
    queue_messages_max: Option<u64>,
    resume_events_max: Option<u64>,
    speaker_takeover: Option<bool>,
    takeover: Option<String>,
    dictations_per_principal_max: Option<u64>,
    sessions_per_principal_max: Option<u64>,
}

/// `[journal]`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalSection {
    keep: Option<String>,
    folder: Option<PathBuf>,
    expiry_seconds: Option<u64>,
}

/// `[authorise]`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthoriseSection {
    mode: Option<String>,
    #[serde(default)]
    tokens: Vec<TokenSection>,
    identify_url: Option<String>,
    authorise_url: Option<String>,
    hook_token_env: Option<String>,
    cache_seconds: Option<u64>,
    timeout_ms: Option<u64>,
}

/// One `[[authorise.tokens]]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenSection {
    principal: String,
    token_env: String,
    roles: Vec<String>,
}

/// One `[recognisers.<name>]`.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum RecogniserSection {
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
    Scripted {
        text: Option<String>,
        #[serde(default)]
        texts: Vec<String>,
        #[serde(default)]
        live: bool,
    },
}

/// Where the journal is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalPlan {
    /// In memory: a restart loses every dictation.
    Memory,
    /// Files in this folder, synced on every step.
    Files(PathBuf),
}

/// One listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenerPlan {
    /// Its address.
    pub address: SocketAddr,
    /// TLS certificate and key files, or plain HTTP.
    pub tls: Option<(PathBuf, PathBuf)>,
}

/// A checked config: everything the server needs, nothing started yet.
pub struct Plan {
    /// The listeners.
    pub listeners: Vec<ListenerPlan>,
    /// The hub's settings and profiles.
    pub hub: HubSettings,
    /// The journal.
    pub journal: JournalPlan,
    /// Who may do what.
    pub access: Access,
    /// The recognisers, not started.
    pub recognisers: BTreeMap<String, MakerPlan>,
    /// The profiles with their placers, not started.
    pub profiles: Vec<ProfilePlan>,
    /// The transports' limits.
    pub limits: TransportLimits,
    /// How the listeners work.
    pub listen: ListenSettings,
    /// Threads for the hub's calls (a cut waits while it is heard).
    pub blocking_threads_max: usize,
    /// A listener of its own for `GET /metrics`, open to whoever reaches it.
    pub metrics_address: Option<SocketAddr>,
    /// The host's admin listener, if any.
    pub admin: Option<crate::admin::AdminPlan>,
    /// Serve the console page at `/`; on by default only with `allow-local`.
    pub console: bool,
    /// Web origins besides the server's own whose pages may open a WebSocket.
    pub allowed_origins: Vec<String>,
    /// Idle time and connections per peer.
    pub connection: crate::listen::ConnectionLimits,
    /// Time between WebSocket pings.
    pub websocket_ping: std::time::Duration,
}

impl Plan {
    /// Starts the recognisers (native workers load their models now) and gives the worlds of
    /// the dictations.
    #[must_use]
    pub fn start_recognisers(&self, metrics: Arc<Metrics>) -> ConfigWorlds {
        let makers: BTreeMap<String, (Maker, bool)> = self
            .recognisers
            .iter()
            .map(|(name, plan)| (name.clone(), (plan.start(), plan.live())))
            .collect();
        ConfigWorlds::new(makers, self.profiles.clone(), metrics)
    }
}

/// Default threads for the hub's calls: enough for every dictation of the default hub to hear
/// at once.
pub const BLOCKING_THREADS_DEFAULT: usize = 128;

/// Reads and checks a config file. `environment` gives the value of an environment variable the
/// file names.
///
/// # Errors
///
/// Every problem found, readable, without secrets.
pub fn check(
    text: &str,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<Plan, Vec<String>> {
    let file: File = toml::from_str(text).map_err(|error| vec![error.message().to_owned()])?;
    let mut problems = Vec::new();
    let listeners = crate::server_limits::listeners(&file.server, &mut problems);
    let metrics_address = crate::server_limits::metrics_address(&file.server, &mut problems);
    let mut hub = hub_settings(&file, &mut problems);
    hub.commit_hold_ms = commit_hold_ms(file.admin.as_ref(), &mut problems);
    let (checked, profiles) = profiles::profiles(&file.profiles, environment, &mut problems);
    hub.profiles = checked;
    let journal = journal(&file.journal, &mut problems);
    let allowed_origins = crate::server_limits::origins(&file.server, &mut problems);
    let access = access(&file.authorise, environment, &mut problems);
    let admin = admin_plan(file.admin.as_ref(), environment, &mut problems).map(|mut admin| {
        admin.hooks = access.hooks().cloned();
        admin
    });
    let recognisers = recognisers(&file.recognisers, environment, &mut problems);
    check_names(&file, &hub, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Plan {
        listeners,
        hub,
        journal,
        access,
        recognisers,
        limits: crate::server_limits::limits(&file.server),
        listen: crate::server_limits::listen_settings(&file.server),
        profiles,
        blocking_threads_max: file
            .server
            .blocking_threads_max
            .unwrap_or(BLOCKING_THREADS_DEFAULT)
            .max(1),
        metrics_address,
        admin,
        console: file
            .server
            .console
            .unwrap_or(file.authorise.mode.as_deref() == Some("allow-local")),
        allowed_origins,
        connection: crate::server_limits::connection_limits(&file.server),
        websocket_ping: crate::server_limits::websocket_ping(&file.server),
    })
}

/// The hub's settings and its expiry, without profiles.
fn hub_settings(file: &File, problems: &mut Vec<String>) -> HubSettings {
    let defaults = HubSettings::default();
    let section = &file.hub;
    let settings = HubSettings {
        dictations_max: section.dictations_max.unwrap_or(defaults.dictations_max),
        kept_sound_ms_total_max: section
            .kept_sound_ms_total_max
            .unwrap_or(defaults.kept_sound_ms_total_max),
        sessions_max: section.sessions_max.unwrap_or(defaults.sessions_max),
        queue_messages_max: section
            .queue_messages_max
            .unwrap_or(defaults.queue_messages_max),
        resume_events_max: section
            .resume_events_max
            .unwrap_or(defaults.resume_events_max),
        resume_seconds: file
            .journal
            .expiry_seconds
            .unwrap_or(defaults.resume_seconds),
        speaker_takeover: section
            .speaker_takeover
            .unwrap_or(defaults.speaker_takeover),
        takeover: takeover_of(section.takeover.as_deref(), defaults.takeover, problems),
        dictations_per_principal_max: section
            .dictations_per_principal_max
            .unwrap_or(defaults.dictations_per_principal_max),
        sessions_per_principal_max: section
            .sessions_per_principal_max
            .unwrap_or(defaults.sessions_per_principal_max),
        ..defaults
    };
    problems.extend(
        settings
            .problems()
            .into_iter()
            .map(|name| format!("hub: {name} out of range")),
    );
    settings
}

/// The journal.
fn journal(section: &JournalSection, problems: &mut Vec<String>) -> JournalPlan {
    match (section.keep.as_deref(), &section.folder) {
        (None | Some("memory"), None) => JournalPlan::Memory,
        (Some("files"), Some(folder)) => JournalPlan::Files(folder.clone()),
        (Some("files"), None) => {
            problems.push("journal.folder: needed when keep = \"files\"".to_owned());
            JournalPlan::Memory
        }
        (None | Some("memory"), Some(_)) => {
            problems.push("journal.folder: only with keep = \"files\"".to_owned());
            JournalPlan::Memory
        }
        (Some(_), _) => {
            problems.push("journal.keep: expected \"memory\" or \"files\"".to_owned());
            JournalPlan::Memory
        }
    }
}

/// Who may do what: nobody, tokens, or every caller on this computer.
fn access(
    section: &AuthoriseSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Access {
    let mut access = Access::deny_all();
    match section.mode.as_deref() {
        None => {}
        Some("allow-local") => access = access.allow_local(),
        Some("tokens") => {
            for (index, token) in section.tokens.iter().enumerate() {
                if let Err(problem) = grant(&mut access, token, environment) {
                    problems.push(format!("authorise.tokens[{index}]{problem}"));
                }
            }
        }
        Some("http") => {
            if let Some(hooks) = http_hooks(section, environment, problems) {
                access = access.with_hooks(std::sync::Arc::new(hooks));
            }
        }
        Some(_) => problems
            .push("authorise.mode: expected \"tokens\", \"http\" or \"allow-local\"".to_owned()),
    }
    if section.mode.as_deref() != Some("tokens") && !section.tokens.is_empty() {
        problems.push("authorise.tokens: only with mode = \"tokens\"".to_owned());
    }
    access
}

/// The host's HTTP hooks of `mode = "http"`.
fn http_hooks(
    section: &AuthoriseSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<crate::hooks::HttpHooks> {
    let url = |value: &Option<String>, name: &str, problems: &mut Vec<String>| {
        let found = value
            .clone()
            .filter(|url| url.starts_with("http://") || url.starts_with("https://"));
        if found.is_none() {
            problems.push(format!(
                "authorise.{name}: expected an http:// or https:// address"
            ));
        }
        found
    };
    let identify_url = url(&section.identify_url, "identify_url", problems);
    let authorise_url = url(&section.authorise_url, "authorise_url", problems);
    let token = match &section.hook_token_env {
        None => None,
        Some(name) => {
            let found = environment(name).filter(|token| !token.is_empty());
            if found.is_none() {
                problems.push(format!("authorise.hook_token_env: {name} is not set"));
            }
            found
        }
    };
    let cache_seconds = section.cache_seconds.unwrap_or(30);
    if cache_seconds > 300 {
        problems.push("authorise.cache_seconds: expected 0 to 300".to_owned());
    }
    let timeout_ms = section.timeout_ms.unwrap_or(2_000);
    if !(100..=30_000).contains(&timeout_ms) {
        problems.push("authorise.timeout_ms: expected 100 to 30000".to_owned());
    }
    Some(crate::hooks::HttpHooks::new(crate::hooks::HookSettings {
        identify_url: identify_url?,
        authorise_url: authorise_url?,
        token,
        cache: std::time::Duration::from_secs(cache_seconds.min(300)),
        timeout: std::time::Duration::from_millis(timeout_ms.clamp(100, 30_000)),
    }))
}

/// Adds one token; the problem after the token's place.
fn grant(
    access: &mut Access,
    token: &TokenSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let delegate = token.roles.iter().any(|role| role == "delegate");
    let metrics = token.roles.iter().any(|role| role == "metrics");
    let named = token
        .roles
        .iter()
        .filter(|role| *role != "delegate" && *role != "metrics");
    let roles: Option<Vec<Role>> = named.map(|role| role_named(role)).collect();
    let roles = roles.ok_or(".roles: speaker, editor, viewer, delegate or metrics")?;
    let variable = &token.token_env;
    let secret = environment(variable).ok_or(format!(".token_env: {variable} is not set"))?;
    access
        .grant(&token.principal, &secret, &roles)
        .map_err(|refused| format!(": {refused:?}"))?;
    if delegate {
        access.allow_delegation(&token.principal);
    }
    if metrics {
        access.allow_metrics(&token.principal);
    }
    Ok(())
}

/// A role by its name.
fn role_named(name: &str) -> Option<Role> {
    [Role::Speaker, Role::Editor, Role::Viewer]
        .into_iter()
        .find(|role| role.name() == name)
}

/// The recognisers, checked but not started.
fn recognisers(
    sections: &BTreeMap<String, RecogniserSection>,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> BTreeMap<String, MakerPlan> {
    let mut plans = BTreeMap::new();
    for (name, section) in sections {
        match recogniser(section, environment) {
            Ok(plan) => drop(plans.insert(name.clone(), plan)),
            Err(problem) => problems.push(format!("recognisers.{name}: {problem}")),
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
    section: &RecogniserSection,
    environment: &dyn Fn(&str) -> Option<String>,
) -> Result<MakerPlan, String> {
    match section {
        RecogniserSection::Native {
            worker,
            arguments,
            environment: variables,
            start_seconds,
            live,
        } => {
            if !worker.is_file() {
                return Err("worker: no such program".to_owned());
            }
            let start = start_seconds.map(Duration::from_secs);
            let parts = (worker.clone(), arguments.clone(), variables.clone(), start);
            Ok(MakerPlan::native(parts, *live))
        }
        RecogniserSection::Http { .. } => http_recogniser(section, environment),
        RecogniserSection::HttpJson(json) => crate::json_recogniser::plan(json, environment),
        RecogniserSection::Scripted { text, texts, live } => {
            let lines: Vec<String> = text.iter().chain(texts).cloned().collect();
            if lines.is_empty() {
                return Err("text or texts: what it hears".to_owned());
            }
            Ok(MakerPlan::Scripted(lines, *live))
        }
    }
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

/// Every recogniser a profile names is configured.
fn check_names(file: &File, hub: &HubSettings, problems: &mut Vec<String>) {
    for (name, profile) in &hub.profiles {
        let settings = profile.settings();
        let named = (0..=u16::MAX)
            .map_while(|number| settings.recogniser(shruti_core::RecogniserNo(number)));
        for recogniser in named {
            if !file.recognisers.contains_key(recogniser.name()) {
                let missing = recogniser.name();
                problems.push(format!(
                    "profiles.{name}: no recogniser {missing} is configured"
                ));
            }
        }
    }
}

/// `takeover = "never" | "explicit" | "sameCaller"`; left out, the default.
fn takeover_of(
    named: Option<&str>,
    default: shruti_server::Takeover,
    problems: &mut Vec<String>,
) -> shruti_server::Takeover {
    use shruti_server::Takeover;
    match named {
        None => default,
        Some("never") => Takeover::Never,
        Some("explicit") => Takeover::Explicit,
        Some("sameCaller") => Takeover::SameCaller,
        Some(_) => {
            problems.push("hub.takeover: expected never, explicit or sameCaller".to_owned());
            default
        }
    }
}

/// How long an unacked dictation is kept: with `[admin]`, its `commit_hold_seconds` (an hour by
/// default, a week at most); without, not at all.
fn commit_hold_ms(admin: Option<&AdminSection>, problems: &mut Vec<String>) -> u64 {
    let Some(admin) = admin else {
        return 0;
    };
    let seconds = admin.commit_hold_seconds.unwrap_or(3_600);
    if seconds > 604_800 {
        problems.push("admin.commit_hold_seconds: expected at most 604800".to_owned());
    }
    seconds.min(604_800).saturating_mul(1_000)
}

/// The admin listener's plan.
fn admin_plan(
    section: Option<&AdminSection>,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<crate::admin::AdminPlan> {
    let section = section?;
    let listen = section.listen.parse::<SocketAddr>();
    if listen.is_err() {
        problems.push("admin.listen: expected host:port".to_owned());
    }
    let mut allowed_from = Vec::new();
    for (index, peer) in section.allowed_from.iter().enumerate() {
        match peer.parse() {
            Ok(address) => allowed_from.push(address),
            Err(_) => problems.push(format!("admin.allowed_from[{index}]: expected an address")),
        }
    }
    if allowed_from.is_empty() {
        problems.push("admin.allowed_from: name at least one address".to_owned());
    }
    let token = environment(&section.token_env).filter(|token| token.len() >= 16);
    if token.is_none() {
        problems.push(format!(
            "admin.token_env: {} is not set, or is shorter than 16 characters",
            section.token_env
        ));
    }
    Some(crate::admin::AdminPlan {
        listen: listen.ok()?,
        allowed_from,
        token: token?,
        hooks: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[server]
listen = [{ address = "127.0.0.1:7700" }]

[journal]
keep = "memory"
expiry_seconds = 300

[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "desk"
token_env = "DESK_TOKEN"
roles = ["speaker"]

[recognisers.stand-in]
kind = "scripted"
text = "valve two is closed"

[profiles.notes.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "stand-in" }]
layout = { fields = [{ id = "notes" }] }
"#;

    fn environment(name: &str) -> Option<String> {
        (name == "DESK_TOKEN").then(|| "secret-of-the-desk".to_owned())
    }

    // covers: REQ-SERVE-007
    #[test]
    fn a_good_file_becomes_a_plan_with_secrets_from_the_environment() {
        let plan = check(GOOD, &environment).unwrap();
        assert_eq!(plan.hub.resume_seconds, 300);
        assert_eq!(plan.journal, JournalPlan::Memory);
        assert!(plan.hub.profiles.contains_key("notes"));
        assert_eq!(plan.listeners.len(), 1);
        assert!(plan.recognisers.contains_key("stand-in"));
    }

    // covers: REQ-SERVE-007
    #[test]
    fn every_problem_is_named_and_no_secret_is_shown() {
        let bad = GOOD
            .replace("127.0.0.1:7700", "not an address")
            .replace("keep = \"memory\"", "keep = \"files\"")
            .replace("roles = [\"speaker\"]", "roles = [\"boss\"]");
        let problems = check(&bad, &environment).err().unwrap();
        let all = problems.join("\n");
        assert!(all.contains("server.listen[0].address"), "{all}");
        assert!(all.contains("journal.folder"), "{all}");
        assert!(all.contains("authorise.tokens[0].roles"), "{all}");
        assert!(!all.contains("secret-of-the-desk"));
        let missing = check(GOOD, &|_name: &str| None).err().unwrap();
        assert_eq!(
            missing,
            vec!["authorise.tokens[0].token_env: DESK_TOKEN is not set"]
        );
    }
}
