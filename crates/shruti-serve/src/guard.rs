//! What a server checks of a browser's requests before anything else:
//!
//! - Under `allow-local` callers on this computer get in by their address alone, so a web page
//!   elsewhere must not reach the server through a name that points here (DNS rebinding): every
//!   request must name a loopback host (`localhost`, `127.0.0.1` or `[::1]`, any port), or it is
//!   refused with 403. A request that names no host (not a browser's) passes.
//! - A WebSocket opened by a page carries the page's `Origin`. Under `allow-local` it must be the
//!   server's own (the same host and port as the request names); otherwise, when the host lists
//!   allowed origins, it must be the server's own or one of them. A request with no `Origin` is
//!   not a browser's and passes; the caller's token still decides.

use axum::extract::Request;
use axum::http::header::{HOST, ORIGIN};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};

/// The host names a request may name under `allow-local`.
const LOOPBACK_NAMES: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// The host and port a request names: its `Host` header, or the authority of its URI (HTTP/2).
#[must_use]
pub fn request_host<'a>(headers: &'a HeaderMap, uri: &'a Uri) -> Option<&'a str> {
    headers
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .or_else(|| uri.authority().map(axum::http::uri::Authority::as_str))
        .map(str::trim)
}

/// The name of a `host[:port]`, without its port.
fn name_of(host: &str) -> &str {
    if host.starts_with('[') {
        return host.split_inclusive(']').next().unwrap_or(host);
    }
    host.split(':').next().unwrap_or(host)
}

/// Whether a `host[:port]` names this computer by a loopback name.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let name = name_of(host);
    LOOPBACK_NAMES
        .iter()
        .any(|loopback| loopback.eq_ignore_ascii_case(name))
}

/// Whether a page of `origin` may open a WebSocket on a request that names `host`: the origin is
/// the server's own (its host and port are the request's), or one of `allowed`.
#[must_use]
pub fn origin_allowed(origin: &str, host: Option<&str>, allowed: &[String]) -> bool {
    let origin = origin.trim().trim_end_matches('/');
    let own = origin
        .split_once("://")
        .map(|(_scheme, authority)| authority)
        .zip(host)
        .is_some_and(|(authority, host)| authority.eq_ignore_ascii_case(host));
    own || allowed.iter().any(|listed| {
        listed
            .trim()
            .trim_end_matches('/')
            .eq_ignore_ascii_case(origin)
    })
}

/// Whether a WebSocket request passes the origin check: see the module's comment.
#[must_use]
pub fn websocket_origin_passes(
    headers: &HeaderMap,
    uri: &Uri,
    local_only: bool,
    allowed: &[String],
) -> bool {
    let Some(origin) = headers.get(ORIGIN) else {
        return true;
    };
    if !local_only && allowed.is_empty() {
        return true;
    }
    let host = request_host(headers, uri);
    origin
        .to_str()
        .is_ok_and(|origin| origin_allowed(origin, host, allowed))
}

/// Middleware under `allow-local`: refuses a request that names a host other than a loopback
/// name.
pub async fn loopback_hosts_only(request: Request, next: Next) -> Response {
    let host = request_host(request.headers(), request.uri());
    if host.is_some_and(|host| !is_loopback_host(host)) {
        return (StatusCode::FORBIDDEN, "host not allowed\n").into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-020
    #[test]
    fn only_loopback_names_pass_under_allow_local() {
        for host in [
            "localhost",
            "LOCALHOST:8080",
            "127.0.0.1:7000",
            "[::1]:9",
            "[::1]",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "evil.example",
            "evil.example:7000",
            "127.0.0.1.evil.example",
            "localhost.evil.example",
            "192.0.2.7:80",
            "[::2]:9",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    // covers: REQ-SERVE-021
    #[test]
    fn an_origin_passes_when_it_is_the_servers_own_or_listed() {
        let host = Some("127.0.0.1:7000");
        assert!(origin_allowed("http://127.0.0.1:7000", host, &[]));
        assert!(!origin_allowed("http://evil.example", host, &[]));
        assert!(!origin_allowed("http://127.0.0.1:7001", host, &[]));
        assert!(!origin_allowed("null", host, &[]));
        let listed = vec!["https://app.example/".to_owned()];
        assert!(origin_allowed("https://APP.example", host, &listed));
        assert!(!origin_allowed("https://app.example.evil", host, &listed));
    }

    // covers: REQ-SERVE-021
    #[test]
    fn a_request_without_an_origin_or_without_a_policy_passes() {
        let uri: Uri = "/v1/ws".parse().unwrap();
        let mut headers = HeaderMap::new();
        assert!(websocket_origin_passes(&headers, &uri, true, &[]));
        let _none = headers.insert(ORIGIN, "http://evil.example".parse().unwrap());
        let _none = headers.insert(HOST, "localhost:7000".parse().unwrap());
        assert!(websocket_origin_passes(&headers, &uri, false, &[]));
        assert!(!websocket_origin_passes(&headers, &uri, true, &[]));
        let listed = vec!["https://app.example".to_owned()];
        assert!(!websocket_origin_passes(&headers, &uri, false, &listed));
    }
}
