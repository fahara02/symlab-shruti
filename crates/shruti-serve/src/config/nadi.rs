//! `[nadi]`: the telemetry's settings. Every value is optional; without the section the server
//! serves its metrics on `GET /metrics` only, with no `site` label and no export.
//!
//! ```toml
//! [nadi]
//! site = "north-1"                       # a bounded label on every budget's series
//!
//! [nadi.otlp]                            # off unless present
//! endpoint = "http://127.0.0.1:4318"     # OTLP/HTTP; /v1/metrics and /v1/traces are added
//! every_seconds = 30                     # 5 to 3600
//! traces = true                          # a span per heard part, too
//! token_env = "OTLP_TOKEN"               # sent as a bearer token, if given
//! ```

use std::time::Duration;

use serde::Deserialize;

use crate::nadi::otlp::OtlpPlan;

/// The most characters of a site label.
pub const SITE_CHARS_MAX: usize = 64;
/// The default time between exports, in seconds.
const EVERY_SECONDS_DEFAULT: u64 = 30;
/// The allowed times between exports, in seconds.
const EVERY_SECONDS: std::ops::RangeInclusive<u64> = 5..=3_600;

/// `[nadi]` as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NadiSection {
    site: Option<String>,
    otlp: Option<OtlpSection>,
}

/// `[nadi.otlp]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OtlpSection {
    endpoint: String,
    every_seconds: Option<u64>,
    traces: Option<bool>,
    token_env: Option<String>,
}

/// The telemetry's checked settings.
#[derive(Clone, Debug, Default)]
pub struct NadiPlan {
    /// The `site` label, if any.
    pub site: Option<String>,
    /// The OTLP export, if on.
    pub otlp: Option<OtlpPlan>,
}

/// Checks `[nadi]`; problems are added, never with a secret.
pub(crate) fn nadi_plan(
    section: &NadiSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> NadiPlan {
    let site = section.site.clone().filter(|site| {
        let fits = fits_site(site);
        if !fits {
            problems.push(format!(
                "nadi.site: 1 to {SITE_CHARS_MAX} letters, digits, '.', '_' or '-'"
            ));
        }
        fits
    });
    let otlp = section
        .otlp
        .as_ref()
        .and_then(|otlp| otlp_plan(otlp, environment, problems));
    NadiPlan { site, otlp }
}

/// A site label: 1 to 64 ASCII letters, digits, `.`, `_` or `-`.
fn fits_site(site: &str) -> bool {
    !site.is_empty()
        && site.len() <= SITE_CHARS_MAX
        && site
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Checks `[nadi.otlp]`.
fn otlp_plan(
    section: &OtlpSection,
    environment: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<OtlpPlan> {
    let before = problems.len();
    let endpoint = section.endpoint.trim().to_owned();
    if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        problems.push("nadi.otlp.endpoint: expected an http:// or https:// address".to_owned());
    }
    let every = section.every_seconds.unwrap_or(EVERY_SECONDS_DEFAULT);
    if !EVERY_SECONDS.contains(&every) {
        problems.push("nadi.otlp.every_seconds: 5 to 3600".to_owned());
    }
    let token = section.token_env.as_ref().and_then(|variable| {
        let token = environment(variable);
        if token.is_none() {
            problems.push(format!("nadi.otlp.token_env: {variable} is not set"));
        }
        token
    });
    (problems.len() == before).then(|| OtlpPlan {
        endpoint,
        every: Duration::from_secs(every),
        traces: section.traces.unwrap_or(false),
        token,
    })
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn checked(
        text: &str,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> (NadiPlan, Vec<String>) {
        let section: NadiSection = toml::from_str(text).unwrap();
        let mut problems = Vec::new();
        let plan = nadi_plan(&section, environment, &mut problems);
        (plan, problems)
    }

    // covers: REQ-NADI-007
    #[test]
    fn otlp_is_off_by_default_and_its_section_is_checked() {
        let none = |_name: &str| None;
        let (plan, problems) = checked("", &none);
        assert!(plan.otlp.is_none() && plan.site.is_none() && problems.is_empty());
        let text = "site = \"north-1\"\n[otlp]\nendpoint = \"http://127.0.0.1:4318\"\n\
                    traces = true\ntoken_env = \"OTLP_TOKEN\"\n";
        let secret = |name: &str| (name == "OTLP_TOKEN").then(|| "very-secret".to_owned());
        let (plan, problems) = checked(text, &secret);
        assert!(problems.is_empty(), "{problems:?}");
        let otlp = plan.otlp.unwrap();
        assert_eq!((otlp.every, otlp.traces), (Duration::from_secs(30), true));
        assert_eq!(plan.site.as_deref(), Some("north-1"));
        assert!(!format!("{otlp:?}").contains("very-secret"));
        let bad = "site = \"a b\"\n[otlp]\nendpoint = \"ftp://x\"\nevery_seconds = 1\n\
                   token_env = \"MISSING\"\n";
        let (plan, problems) = checked(bad, &none);
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(plan.otlp.is_none() && plan.site.is_none());
        assert!(
            toml::from_str::<NadiSection>("colour = 1").is_err(),
            "unknown keys"
        );
    }
}
