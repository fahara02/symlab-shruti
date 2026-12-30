//! What the binary serves besides the transports: the console page at `/` (when the config turns
//! it on), `GET /healthz` (the process answers) and `GET /readyz` (its recognisers are loaded,
//! its journal writes, and it does not drain). Neither health answer needs a caller or tells
//! more than yes or no.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use ring::digest::{SHA256, digest};

use crate::served::Served;

/// The console: one page with its style and script inside, no other file and no CDN.
pub const CONSOLE_HTML: &str = include_str!("../console/index.html");

/// What the console page may do: run its own inline scripts, named by their SHA-256 hashes
/// (worked out once from the page this binary carries, so they stay right whatever it holds),
/// the microphone worklet it makes from a blob, its inline style, and connections to this
/// server only. No other script runs, not even one injected into the page.
#[must_use]
pub fn console_policy() -> &'static str {
    static POLICY: OnceLock<String> = OnceLock::new();
    POLICY.get_or_init(|| policy_for(CONSOLE_HTML))
}

/// The policy for a page with these inline scripts.
fn policy_for(html: &str) -> String {
    let hashes: Vec<String> = inline_scripts(html)
        .into_iter()
        .map(|script| {
            let hash = digest(&SHA256, script.as_bytes());
            let text = base64::engine::general_purpose::STANDARD.encode(hash.as_ref());
            format!("'sha256-{text}'")
        })
        .collect();
    format!(
        "default-src 'none'; script-src {} blob:; style-src 'unsafe-inline'; \
         connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'",
        hashes.join(" ")
    )
}

/// The text of every inline `<script>` element of a page (not those with a `src`).
fn inline_scripts(html: &str) -> Vec<&str> {
    let mut scripts = Vec::new();
    let mut rest = html;
    while let Some((_before, tag)) = rest.split_once("<script") {
        let Some((attributes, opened)) = tag.split_once('>') else {
            break;
        };
        let Some((script, after)) = opened.split_once("</script>") else {
            break;
        };
        if !attributes.contains("src=") {
            scripts.push(script);
        }
        rest = after;
    }
    scripts
}

/// `GET /`: the console page.
pub async fn console() -> Response {
    let headers = [
        (CONTENT_TYPE, "text/html; charset=utf-8"),
        (CONTENT_SECURITY_POLICY, console_policy()),
        (CACHE_CONTROL, "no-store"),
    ];
    (headers, CONSOLE_HTML).into_response()
}

/// `GET /healthz`: the process answers.
pub async fn alive() -> Response {
    (StatusCode::OK, "ok\n").into_response()
}

/// `GET /readyz`: 200 when the recognisers are loaded, no journal write has failed and the server
/// does not drain; 503 otherwise. No detail either way.
pub async fn ready(State(served): State<Arc<Served>>) -> Response {
    let loaded = served.options.ready.load(Ordering::Relaxed);
    let journal_writes = served.metrics.counts().journal_failures == 0;
    let draining = served.metrics.phases().draining || served.hub.draining();
    if loaded && journal_writes && !draining {
        (StatusCode::OK, "ready\n").into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "not ready\n").into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `script-src` part of a policy.
    fn script_source(policy: &str) -> &str {
        policy
            .split(';')
            .map(str::trim)
            .find(|part| part.starts_with("script-src"))
            .unwrap()
    }

    // covers: REQ-SERVE-012, REQ-SERVE-032
    #[test]
    fn inline_scripts_run_by_their_hashes_only() {
        let page = "<p>x</p><script>alert(1)</script><script src=\"a.js\"></script>";
        let policy = policy_for(page);
        assert_eq!(
            script_source(&policy),
            "script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI=' blob:"
        );
        let console = script_source(console_policy());
        assert!(!console.contains("unsafe-inline"), "{console}");
        assert_eq!(
            console.matches("'sha256-").count(),
            inline_scripts(CONSOLE_HTML).len()
        );
        assert!(!inline_scripts(CONSOLE_HTML).is_empty());
    }
}
