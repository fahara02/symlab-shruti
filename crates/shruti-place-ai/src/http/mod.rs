//! Models reached over HTTP: one JSON request, one JSON answer, blocking, with TLS by rustls.
//! The placer's budget is a hard deadline: connecting, sending and reading all end by it, and
//! the answer is read up to a bounded size. No heard word, answer or key reaches a log, an error
//! or a `Debug` form; the request body carries the words to the provider, as it must.

#[cfg(feature = "anthropic")]
pub(crate) mod anthropic;
#[cfg(feature = "openai")]
pub(crate) mod openai;
pub(crate) mod settings;

use std::io::ErrorKind;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value as Json;

use crate::failure::AiFailure;
use settings::{ModelSettings, SetupError};

/// A provider's endpoint and the client that reaches it.
pub(crate) struct Exchange {
    pub(crate) settings: ModelSettings,
    endpoint: String,
    agent: ureq::Agent,
}

impl Exchange {
    /// An exchange for these settings; nothing is sent yet.
    pub(crate) fn new(settings: ModelSettings) -> Result<Exchange, SetupError> {
        settings.check_plain()?;
        Ok(Exchange {
            endpoint: settings.endpoint(),
            agent: agent_for(&settings),
            settings,
        })
    }

    /// Posts `body` with `headers` and the settings' own; the answer's JSON, by `deadline`.
    pub(crate) fn post(
        &self,
        body: &Json,
        headers: &[(&str, String)],
        deadline: Instant,
    ) -> Result<Json, AiFailure> {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(AiFailure::TimedOut)?;
        let connect = Duration::from_millis(self.settings.connect_timeout.0).min(left);
        let bytes = serde_json::to_vec(body).map_err(|_| AiFailure::Error)?;
        let mut builder = self
            .agent
            .post(&self.endpoint)
            .config()
            .timeout_global(Some(left))
            .timeout_connect(Some(connect))
            .build()
            .header("Content-Type", "application/json")
            .header("Accept", "application/json");
        for (name, value) in headers {
            builder = builder.header(*name, value);
        }
        for (name, value) in &self.settings.headers {
            builder = builder.header(name, value.reveal());
        }
        let mut response = builder
            .send(bytes.as_slice())
            .map_err(|error| failure_of_error(&error))?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(failure_of_status(status));
        }
        let answer = response
            .body_mut()
            .with_config()
            .limit(self.settings.answer_bytes_max)
            .read_to_vec()
            .map_err(|error| failure_of_error(&error))?;
        serde_json::from_slice(&answer).map_err(|_| AiFailure::Broken)
    }
}

/// The failure a status other than success stands for.
///
/// A key or address the provider does not take, a provider that asks to slow down or is
/// overloaded (529), or a server error is a provider out of reach; any other refusal is of this
/// request.
pub(crate) const fn failure_of_status(status: u16) -> AiFailure {
    match status {
        401 | 403 | 404 | 429 => AiFailure::Unavailable,
        408 => AiFailure::TimedOut,
        400..=499 => AiFailure::Refused,
        500..=599 => AiFailure::Unavailable,
        _ => AiFailure::Broken,
    }
}

/// The failure an error of the exchange stands for.
fn failure_of_error(error: &ureq::Error) -> AiFailure {
    match error {
        ureq::Error::Timeout(_) => AiFailure::TimedOut,
        ureq::Error::Io(io) => failure_of_io(io.kind()),
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Tls(_)
        | ureq::Error::Rustls(_) => AiFailure::Unavailable,
        ureq::Error::Protocol(_)
        | ureq::Error::BodyExceedsLimit(_)
        | ureq::Error::LargeResponseHeader(..)
        | ureq::Error::TooManyRedirects
        | ureq::Error::RedirectFailed => AiFailure::Broken,
        ureq::Error::StatusCode(_)
        | ureq::Error::Http(_)
        | ureq::Error::BadUri(_)
        | ureq::Error::InvalidProxyUrl
        | ureq::Error::Pem(_)
        | ureq::Error::RequireHttpsOnly(_)
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::TlsRequired
        | ureq::Error::Other(_)
        | _ => AiFailure::Error,
    }
}

/// Input and output errors that mean the time ran out.
const TIME_RAN_OUT: [ErrorKind; 2] = [ErrorKind::TimedOut, ErrorKind::WouldBlock];

/// Input and output errors that mean the server is not there, or went away.
const SERVER_GONE: [ErrorKind; 9] = [
    ErrorKind::ConnectionRefused,
    ErrorKind::ConnectionReset,
    ErrorKind::ConnectionAborted,
    ErrorKind::NotConnected,
    ErrorKind::AddrNotAvailable,
    ErrorKind::BrokenPipe,
    ErrorKind::UnexpectedEof,
    ErrorKind::HostUnreachable,
    ErrorKind::NetworkUnreachable,
];

/// The failure an input or output error stands for.
fn failure_of_io(kind: ErrorKind) -> AiFailure {
    if TIME_RAN_OUT.contains(&kind) {
        AiFailure::TimedOut
    } else if SERVER_GONE.contains(&kind) {
        AiFailure::Unavailable
    } else {
        AiFailure::Error
    }
}

/// The cryptography of TLS: *ring*, which builds with a Rust toolchain and a C compiler alone.
/// rustls marks it deprecated for its want of post-quantum key exchange; classical TLS 1.2 and
/// 1.3 are unchanged.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The HTTP client: TLS by rustls on ring with the system's trusted roots, no redirect, no
/// proxy, statuses read here rather than turned into errors.
fn agent_for(settings: &ModelSettings) -> ureq::Agent {
    let provider = Arc::new(ring_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(provider)
        .build();
    ureq::config::Config::builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .user_agent(concat!("shruti-place-ai/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_millis(settings.connect_timeout.0)))
        .tls_config(tls)
        .build()
        .new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_say_where_it_went_wrong() {
        assert_eq!(failure_of_status(400), AiFailure::Refused);
        assert_eq!(failure_of_status(401), AiFailure::Unavailable);
        assert_eq!(failure_of_status(429), AiFailure::Unavailable);
        assert_eq!(failure_of_status(529), AiFailure::Unavailable);
        assert_eq!(failure_of_status(408), AiFailure::TimedOut);
        assert_eq!(failure_of_status(302), AiFailure::Broken);
    }
}
