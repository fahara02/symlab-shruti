//! The host's parts of the config: the HTTP hooks (`[authorise] mode = "http"`), the admin
//! listener (`[admin]`) and who may take over a speaker (`[hub] takeover`).

use std::net::SocketAddr;

use super::{AdminSection, AuthoriseSection};
use crate::access::Access;

/// The host's HTTP hooks of `mode = "http"`.
pub(super) fn http_hooks(
    section: &AuthoriseSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<crate::hooks::HttpHooks> {
    let identify_url = hook_url(section.identify_url.as_ref(), "identify_url", problems);
    let authorise_url = hook_url(section.authorise_url.as_ref(), "authorise_url", problems);
    let vocabulary_url = section
        .vocabulary_url
        .as_ref()
        .and_then(|_set| hook_url(section.vocabulary_url.as_ref(), "vocabulary_url", problems));
    let token = hook_token(section, environment, problems);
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
        vocabulary_url,
        token,
        cache: std::time::Duration::from_secs(cache_seconds.min(300)),
        timeout: std::time::Duration::from_millis(timeout_ms.clamp(100, 30_000)),
    }))
}
/// A hook's address: http:// or https://, or its problem.
fn hook_url(value: Option<&String>, name: &str, problems: &mut Vec<String>) -> Option<String> {
    let found = value
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .cloned();
    if found.is_none() {
        problems.push(format!(
            "authorise.{name}: expected an http:// or https:// address"
        ));
    }
    found
}

/// The token sent to the hooks, from `hook_token_env`, if named.
fn hook_token(
    section: &AuthoriseSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<String> {
    let name = section.hook_token_env.as_ref()?;
    let found = environment(name).filter(|token| !token.is_empty());
    if found.is_none() {
        problems.push(format!("authorise.hook_token_env: {name} is not set"));
    }
    found
}

/// How long an unacked dictation is kept: with `[admin]`, its `commit_hold_seconds` (an hour by
/// default, a week at most); without, not at all.
pub(super) fn commit_hold_ms(admin: Option<&AdminSection>, problems: &mut Vec<String>) -> u64 {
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
pub(super) fn admin_plan(
    section: Option<&AdminSection>,
    access: &Access,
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
        hooks: access.hooks().cloned(),
        sound_spool: section.sound_spool.clone(),
        sound_spool_bytes_max: section.sound_spool_bytes_max.unwrap_or(2_000_000_000),
        spool: None,
    })
}
/// `takeover = "never" | "explicit" | "sameCaller"`; left out, the default.
pub(super) fn takeover_of(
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
