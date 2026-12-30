//! The host's HTTP hooks (`[authorise] mode = "http"`): the hub asks the host who a caller is
//! (identify) and what it may do (authorise), over HTTP, as `docs/host-api.md` writes. Authorise
//! answers are cached for a while, so the messages of a session never wait on the host; grants the
//! host pushes answer first, without a call. A slow, failing or malformed answer counts as "no".
//!
//! The host may name a tenant for a caller. The hub's caller has no field for it, so the tenant
//! rides inside the principal, joined by a control character no host name may hold, and is split
//! out again for the hooks and the committer ([`split`]).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use shruti_server::{Ask, Caller, Role};

/// What joins a tenant to a principal inside the hub.
const TENANT_JOIN: char = '\u{1f}';
/// The most characters of a name (principal, person, tenant, reason) a hook may give.
pub const NAME_CHARS_MAX: usize = 128;
/// The most bytes of a hook's answer.
const ANSWER_BYTES_MAX: u64 = 16 * 1024;
/// The most cached answers; past it the cache starts again empty.
const CACHE_ENTRIES_MAX: usize = 100_000;

/// The hooks' settings, from the config.
#[derive(Clone, Debug)]
pub struct HookSettings {
    /// Where identify is.
    pub identify_url: String,
    /// Where authorise is.
    pub authorise_url: String,
    /// Where vocabulary is (a dictation's key terms for the recognisers), if the host has one.
    pub vocabulary_url: Option<String>,
    /// The token sent to both, if any.
    pub token: Option<String>,
    /// How long an authorise answer is kept.
    pub cache: Duration,
    /// How long a hook may take.
    pub timeout: Duration,
}

/// A grant the host pushed: a person's roles on one dictation, until a moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostGrant {
    /// The roles.
    pub roles: Vec<Role>,
    /// Until when (milliseconds since the epoch); `None`: until deleted.
    pub until_ms: Option<u64>,
}

/// The HTTP hooks, their cache and the host's grants.
pub struct HttpHooks {
    settings: HookSettings,
    agent: ureq::Agent,
    cache: Mutex<BTreeMap<String, (Instant, bool)>>,
    grants: Mutex<BTreeMap<(String, String), HostGrant>>,
    reasons: Mutex<BTreeMap<(String, String), String>>,
    vocabularies: Mutex<BTreeMap<String, Kept>>,
}

/// A vocabulary as kept: when it was asked, and its words.
type Kept = (Instant, std::sync::Arc<[String]>);

/// The most key terms a dictation's vocabulary gives.
pub const VOCABULARY_WORDS_MAX: usize = 200;

/// A name a host may give: 1 to 128 characters, no control character.
fn fits(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= NAME_CHARS_MAX
        && !name.chars().any(char::is_control)
}

/// Splits the hub's principal into the host's principal and its tenant, if any.
#[must_use]
pub fn split(principal: &str) -> (&str, Option<&str>) {
    match principal.split_once(TENANT_JOIN) {
        Some((tenant, principal)) => (principal, Some(tenant)),
        None => (principal, None),
    }
}

/// The cryptography of TLS for hooks on https: *ring*, as shruti-hear uses.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The milliseconds since the epoch now.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

impl HttpHooks {
    /// Hooks with these settings.
    #[must_use]
    pub fn new(settings: HookSettings) -> HttpHooks {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(std::sync::Arc::new(ring_provider()))
            .build();
        let agent = ureq::config::Config::builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .timeout_global(Some(settings.timeout))
            .tls_config(tls)
            .build()
            .new_agent();
        HttpHooks {
            agent,
            settings,
            cache: Mutex::new(BTreeMap::new()),
            grants: Mutex::new(BTreeMap::new()),
            reasons: Mutex::new(BTreeMap::new()),
            vocabularies: Mutex::new(BTreeMap::new()),
        }
    }

    /// Posts JSON to a hook; its status and JSON answer, or `None` when it failed.
    fn post(&self, url: &str, body: &Value) -> Option<(u16, Value)> {
        self.post_traced(url, body, None)
    }

    /// As [`HttpHooks::post`], with a `traceparent` header when one is given.
    fn post_traced(&self, url: &str, body: &Value, trace: Option<&str>) -> Option<(u16, Value)> {
        let mut request = self
            .agent
            .post(url)
            .header("Content-Type", "application/json");
        if let Some(trace) = trace {
            request = request.header("traceparent", trace);
        }
        if let Some(token) = &self.settings.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = request.send(body.to_string()).ok()?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(ANSWER_BYTES_MAX)
            .read_to_string()
            .ok()?;
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).ok()?
        };
        Some((status, value))
    }

    /// Asks identify who presents this token; `None`: an unknown caller.
    #[must_use]
    pub fn identify(&self, token: &str, peer: Option<std::net::SocketAddr>) -> Option<Caller> {
        let peer = peer.map(|peer| peer.to_string());
        let (status, answer) = self.post(
            &self.settings.identify_url,
            &json!({ "token": token, "peer": peer }),
        )?;
        if status != 200 {
            return None;
        }
        let principal = answer
            .get("principal")?
            .as_str()
            .filter(|name| fits(name))?;
        let text = |key: &str| answer.get(key).and_then(Value::as_str);
        let person = text("onBehalfOf");
        let tenant = text("tenant");
        if person.is_some_and(|name| !fits(name)) || tenant.is_some_and(|name| !fits(name)) {
            return None;
        }
        let principal = match tenant {
            Some(tenant) => format!("{tenant}{TENANT_JOIN}{principal}"),
            None => principal.to_owned(),
        };
        Some(Caller::new(&principal).acting_for(person))
    }

    /// Whether the caller may do what it asks: a grant first, then the cache, then the hook.
    #[must_use]
    pub fn authorise(&self, caller: &Caller, ask: &Ask<'_>) -> bool {
        let Some((kind, target, role)) = describe(ask) else {
            // A delegation is the host's to decide in identify: its answer named the person.
            return matches!(ask, Ask::Delegate { .. });
        };
        let person = caller.on_behalf_of.as_deref().unwrap_or(&caller.principal);
        if kind != "open"
            && let Some(allowed) = self.granted(target, person, role)
        {
            return allowed;
        }
        let key = format!(
            "{}\u{0}{}\u{0}{kind}\u{0}{target}\u{0}{}",
            caller.principal,
            person,
            role.name()
        );
        if let Some(cached) = self.cached(&key) {
            return cached;
        }
        let allowed = self.ask_host(caller, (kind, target, role), person);
        self.remember(key, allowed);
        allowed
    }

    /// Asks the authorise hook; keeps the reason of a refusal for the closing message.
    fn ask_host(
        &self,
        caller: &Caller,
        (kind, target, role): (&str, &str, Role),
        person: &str,
    ) -> bool {
        let (principal, tenant) = split(&caller.principal);
        let target_key = if kind == "open" {
            "profile"
        } else {
            "dictationId"
        };
        let body = json!({
            "principal": principal,
            "onBehalfOf": caller.on_behalf_of,
            "tenant": tenant,
            "ask": { "kind": kind, target_key: target, "role": role.name() },
        });
        let answer = self.post(&self.settings.authorise_url, &body);
        let allowed = answer.as_ref().is_some_and(|(status, value)| {
            *status == 200 && value.get("allow").and_then(Value::as_bool) == Some(true)
        });
        if !allowed && kind != "open" {
            let reason = answer
                .as_ref()
                .and_then(|(_status, value)| value.get("reason").and_then(Value::as_str))
                .filter(|reason| fits(reason))
                .unwrap_or("notAllowed");
            self.keep_reason(target, person, reason);
        }
        allowed
    }

    fn granted(&self, dictation: &str, person: &str, role: Role) -> Option<bool> {
        let grants = self.grants.lock().unwrap_or_else(PoisonError::into_inner);
        let grant = grants.get(&(dictation.to_owned(), person.to_owned()))?;
        let live = grant.until_ms.is_none_or(|until| now_ms() < until);
        Some(live && grant.roles.contains(&role))
    }

    fn cached(&self, key: &str) -> Option<bool> {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, allowed) = cache.get(key)?;
        (at.elapsed() < self.settings.cache).then_some(*allowed)
    }

    fn remember(&self, key: String, allowed: bool) {
        if self.settings.cache.is_zero() {
            return;
        }
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= CACHE_ENTRIES_MAX {
            cache.clear();
        }
        let _old = cache.insert(key, (Instant::now(), allowed));
    }

    fn keep_reason(&self, dictation: &str, person: &str, reason: &str) {
        let mut reasons = self.reasons.lock().unwrap_or_else(PoisonError::into_inner);
        if reasons.len() >= CACHE_ENTRIES_MAX {
            reasons.clear();
        }
        let _old = reasons.insert((dictation.to_owned(), person.to_owned()), reason.to_owned());
    }

    /// A dictation's key terms from the host's vocabulary hook (`{ dictationId }` → `{ words }`),
    /// kept for the cache time; empty when the host has no hook or it failed. At most
    /// [`VOCABULARY_WORDS_MAX`], each 1 to 64 characters.
    #[must_use]
    pub fn vocabulary(&self, dictation: &str) -> std::sync::Arc<[String]> {
        self.vocabulary_traced(dictation, None)
    }

    /// As [`HttpHooks::vocabulary`], sending the dictation's `traceparent` when one is given.
    #[must_use]
    pub fn vocabulary_traced(
        &self,
        dictation: &str,
        trace: Option<&str>,
    ) -> std::sync::Arc<[String]> {
        let Some(url) = &self.settings.vocabulary_url else {
            return std::sync::Arc::from(Vec::new());
        };
        if let Some(words) = self.kept_vocabulary(dictation) {
            return words;
        }
        let words: std::sync::Arc<[String]> =
            std::sync::Arc::from(self.ask_vocabulary(url, dictation, trace));
        let mut kept = self
            .vocabularies
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= CACHE_ENTRIES_MAX {
            kept.clear();
        }
        let _old = kept.insert(
            dictation.to_owned(),
            (Instant::now(), std::sync::Arc::clone(&words)),
        );
        words
    }

    /// A dictation's vocabulary while it is still fresh.
    fn kept_vocabulary(&self, dictation: &str) -> Option<std::sync::Arc<[String]>> {
        let kept = self
            .vocabularies
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (at, words) = kept.get(dictation)?;
        (at.elapsed() < self.settings.cache.max(Duration::from_secs(5)))
            .then(|| std::sync::Arc::clone(words))
    }

    /// Asks the vocabulary hook; the words that fit, or none.
    fn ask_vocabulary(&self, url: &str, dictation: &str, trace: Option<&str>) -> Vec<String> {
        self.post_traced(url, &json!({ "dictationId": dictation }), trace)
            .filter(|(status, _value)| *status == 200)
            .and_then(|(_status, value)| value.get("words").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .filter(|word| !word.is_empty() && word.chars().count() <= 64)
            .filter(|word| !word.chars().any(char::is_control))
            .take(VOCABULARY_WORDS_MAX)
            .map(str::to_owned)
            .collect()
    }

    /// The reason the host gave for withdrawing a person's right on a dictation, once.
    #[must_use]
    pub fn reason(&self, dictation: &str, person: &str) -> Option<String> {
        let mut reasons = self.reasons.lock().unwrap_or_else(PoisonError::into_inner);
        reasons.remove(&(dictation.to_owned(), person.to_owned()))
    }

    /// The host grants a person roles on a dictation.
    pub fn grant(&self, dictation: &str, person: &str, grant: HostGrant) {
        self.forget(dictation, person);
        let mut grants = self.grants.lock().unwrap_or_else(PoisonError::into_inner);
        let _old = grants.insert((dictation.to_owned(), person.to_owned()), grant);
    }

    /// The host takes a grant back, with a reason: the person may do nothing more there, and
    /// their cached answers for it go.
    pub fn ungrant(&self, dictation: &str, person: &str, reason: &str) {
        self.forget(dictation, person);
        let mut grants = self.grants.lock().unwrap_or_else(PoisonError::into_inner);
        let _old = grants.insert(
            (dictation.to_owned(), person.to_owned()),
            HostGrant {
                roles: Vec::new(),
                until_ms: None,
            },
        );
        drop(grants);
        self.keep_reason(dictation, person, reason);
    }

    /// Drops the cached answers about a person on a dictation.
    fn forget(&self, dictation: &str, person: &str) {
        let needle = format!("\u{0}{person}\u{0}");
        let tail = format!("\u{0}{dictation}\u{0}");
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.retain(|key, _answer| !(key.contains(&needle) && key.contains(&tail)));
    }
}

/// An ask as the hook names it: its kind, its target (profile or dictation) and its role.
fn describe<'a>(ask: &Ask<'a>) -> Option<(&'static str, &'a str, Role)> {
    match ask {
        Ask::Open { profile, role } => Some(("open", profile, *role)),
        Ask::Attach { dictation, role } => Some(("attach", dictation.as_str(), *role)),
        Ask::Send { dictation, role } => Some(("message", dictation.as_str(), *role)),
        Ask::Delegate { .. } => None,
        // An ask added to shruti-server after this crate: refused.
        _ => Some(("unknown", "", Role::Viewer)),
    }
}

impl std::fmt::Debug for HttpHooks {
    /// Neither the token nor any name.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpHooks")
            .field("cache_ms", &self.settings.cache.as_millis())
            .field("timeout_ms", &self.settings.timeout.as_millis())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tenant_rides_inside_the_principal_and_comes_out_again() {
        let joined = format!("t-3{TENANT_JOIN}user-17");
        assert_eq!(split(&joined), ("user-17", Some("t-3")));
        assert_eq!(split("user-17"), ("user-17", None));
        assert!(!fits(&joined), "a joined principal is never a host name");
        assert!(fits("person-4711"));
    }
}
