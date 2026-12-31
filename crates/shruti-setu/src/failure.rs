//! What went wrong with a provider, read the same way for every one: an HTTP status (with its
//! `Retry-After`), an error of the exchange, or an error of a socket. The statuses are read by
//! [`HearFailure::of_http_status`]: 401 and 403 are `Auth`, 402 and 429 `Quota`, other 4xx
//! `Rejected`, 5xx `Unavailable`. A TLS handshake that failed is `Tls`, apart from a server out
//! of reach.

use std::io::{self, ErrorKind};

use shruti_hear::HearFailure;

/// The failure a response other than success stands for: its status, with its `Retry-After`.
pub(crate) fn failure_of_response<Body>(response: &ureq::http::Response<Body>) -> HearFailure {
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok());
    HearFailure::of_http_status(response.status().as_u16(), retry_after)
}

/// The failure an error of the exchange stands for.
pub(crate) fn failure_of_error(error: &ureq::Error) -> HearFailure {
    match error {
        ureq::Error::Timeout(_) => HearFailure::TimedOut,
        ureq::Error::Io(io) => failure_of_io(io),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::Pem(_) => HearFailure::Tls,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => HearFailure::Unavailable,
        ureq::Error::Protocol(_)
        | ureq::Error::BodyExceedsLimit(_)
        | ureq::Error::LargeResponseHeader(..)
        | ureq::Error::TooManyRedirects
        | ureq::Error::RedirectFailed => HearFailure::Broken,
        ureq::Error::StatusCode(_)
        | ureq::Error::Http(_)
        | ureq::Error::BadUri(_)
        | ureq::Error::InvalidProxyUrl
        | ureq::Error::RequireHttpsOnly(_)
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::TlsRequired
        | ureq::Error::Other(_)
        | _ => HearFailure::Error,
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

/// The failure an input or output error stands for: one that carries a TLS error is `Tls`.
pub(crate) fn failure_of_io(error: &io::Error) -> HearFailure {
    if is_tls(error) {
        HearFailure::Tls
    } else if TIME_RAN_OUT.contains(&error.kind()) {
        HearFailure::TimedOut
    } else if SERVER_GONE.contains(&error.kind()) {
        HearFailure::Unavailable
    } else {
        HearFailure::Error
    }
}

/// True for an input or output error that carries a TLS error: a handshake that failed.
pub(crate) fn is_tls(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<rustls::Error>())
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-FAIL-003
    #[test]
    #[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
    fn a_tls_error_is_told_apart_from_a_server_out_of_reach() {
        let handshake = io::Error::new(
            ErrorKind::InvalidData,
            rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer),
        );
        assert_eq!(failure_of_io(&handshake), HearFailure::Tls);
        let refused = io::Error::from(ErrorKind::ConnectionRefused);
        assert_eq!(failure_of_io(&refused), HearFailure::Unavailable);
        let slow = io::Error::from(ErrorKind::TimedOut);
        assert_eq!(failure_of_io(&slow), HearFailure::TimedOut);
        assert_eq!(
            failure_of_error(&ureq::Error::ConnectionFailed),
            HearFailure::Unavailable
        );
        assert_eq!(
            failure_of_error(&ureq::Error::Io(handshake)),
            HearFailure::Tls
        );
    }
}
