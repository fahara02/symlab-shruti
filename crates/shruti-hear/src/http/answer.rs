//! Reading the server's answer: the status and the errors of the exchange as a
//! [`HearFailure`], the JSON as text and word times. Nothing of the answer is logged.

use std::io::ErrorKind;

use serde_json::Value;
use shruti_core::{Spoken, WordTime};

use crate::recognise::{HearFailure, Heard, HeardTimed};

/// Milliseconds in a second, as a power of ten.
const MILLISECOND_DIGITS: i32 = 3;

/// The failure a status other than success stands for: [`HearFailure::of_http_status`].
#[cfg(test)]
fn failure_of_status(status: u16) -> HearFailure {
    HearFailure::of_http_status(status, None)
}

/// The failure a response other than success stands for: its status, with its `Retry-After`.
pub(crate) fn failure_of_response<Body>(response: &ureq::http::Response<Body>) -> HearFailure {
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok());
    HearFailure::of_http_status(response.status().as_u16(), retry_after)
}

/// The failure an error of the exchange stands for. A failed TLS handshake (a certificate the
/// trusted roots do not vouch for, or no trusted roots) is [`HearFailure::Tls`], apart from a
/// server out of reach.
pub(crate) fn failure_of_error(error: &ureq::Error) -> HearFailure {
    match error {
        ureq::Error::Timeout(_) => HearFailure::TimedOut,
        ureq::Error::Io(io) if is_tls(io) => HearFailure::Tls,
        ureq::Error::Io(io) => failure_of_io(io.kind()),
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

/// True for an input or output error that carries a TLS error: a handshake that failed.
pub(crate) fn is_tls(error: &std::io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<rustls::Error>())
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
fn failure_of_io(kind: ErrorKind) -> HearFailure {
    if TIME_RAN_OUT.contains(&kind) {
        HearFailure::TimedOut
    } else if SERVER_GONE.contains(&kind) {
        HearFailure::Unavailable
    } else {
        HearFailure::Error
    }
}

/// The text of a `json` or `verbose_json` answer, and its word times when every word has one.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON or has no `text`.
pub(crate) fn heard_of(body: &[u8]) -> Result<HeardTimed, HearFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| HearFailure::Broken)?;
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or(HearFailure::Broken)?;
    let times = value
        .get("words")
        .and_then(Value::as_array)
        .map(|words| word_times(words))
        .unwrap_or_default();
    Ok(HeardTimed {
        heard: Heard {
            text: Spoken::new(text.trim().to_owned()),
            confidence: None,
        },
        times,
        provisional: false,
    })
}

/// The time of every word, or none when one of them has no readable time.
fn word_times(words: &[Value]) -> Vec<WordTime> {
    words
        .iter()
        .map(word_time)
        .collect::<Option<Vec<WordTime>>>()
        .unwrap_or_default()
}

/// The time of one word, from its `start` and `end` in seconds.
fn word_time(word: &Value) -> Option<WordTime> {
    let start_ms = milliseconds(&word.get("start")?.as_number()?.to_string())?;
    let end_ms = milliseconds(&word.get("end")?.as_number()?.to_string())?;
    Some(WordTime { start_ms, end_ms })
}

/// Whole milliseconds in a number of seconds written in decimal, such as `1.25` or `3e-6`,
/// rounded down. `None` for a negative number or one too large.
pub(crate) fn milliseconds(seconds: &str) -> Option<u32> {
    let (mantissa, exponent) = match seconds.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (seconds, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    if whole.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let fraction_digits = i32::try_from(fraction.len()).ok()?;
    let shift = exponent
        .checked_add(MILLISECOND_DIGITS)?
        .checked_sub(fraction_digits)?;
    let value = if shift >= 0 {
        let scale = 10_u64.checked_pow(shift.unsigned_abs())?;
        digits.parse::<u64>().ok()?.checked_mul(scale)?
    } else {
        let dropped = usize::try_from(shift.unsigned_abs()).ok()?;
        let kept = digits.len().saturating_sub(dropped);
        digits.get(..kept).map_or(Some(0), whole_number)?
    };
    u32::try_from(value).ok()
}

/// A run of digits as a number; an empty run is 0.
fn whole_number(digits: &str) -> Option<u64> {
    if digits.is_empty() {
        return Some(0);
    }
    digits.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_become_milliseconds() {
        let cases = [
            ("0", Some(0)),
            ("0.0", Some(0)),
            ("1.25", Some(1_250)),
            ("1.2345", Some(1_234)),
            ("12", Some(12_000)),
            ("3e-6", Some(0)),
            ("1.5e1", Some(15_000)),
            ("-1.0", None),
            ("1e20", None),
            (".5", None),
        ];
        for (seconds, wanted) in cases {
            assert_eq!(milliseconds(seconds), wanted, "{seconds}");
        }
    }

    #[test]
    fn statuses_say_where_it_went_wrong() {
        assert_eq!(
            failure_of_status(400),
            HearFailure::Rejected { status: 400 }
        );
        assert_eq!(
            failure_of_status(413),
            HearFailure::Rejected { status: 413 }
        );
        assert_eq!(
            failure_of_status(401),
            HearFailure::Auth { status: Some(401) }
        );
        assert_eq!(
            failure_of_status(429),
            HearFailure::Quota {
                status: Some(429),
                retry_after_s: None
            }
        );
        assert_eq!(failure_of_status(503), HearFailure::Unavailable);
        assert_eq!(failure_of_status(408), HearFailure::TimedOut);
        assert_eq!(failure_of_status(302), HearFailure::Broken);
    }

    #[test]
    fn answers_give_text_and_times() {
        let body = br#"{"text":" No water. ","words":[
            {"word":"No","start":0.0,"end":0.32},{"word":"water.","start":0.32,"end":0.9}]}"#;
        let heard = heard_of(body).unwrap();
        assert_eq!(heard.heard.text.as_str(), "No water.");
        assert_eq!(heard.times.len(), 2);
        assert_eq!(heard.times[1].end_ms, 900);
        let partial = br#"{"text":"No water","words":[{"start":0.0,"end":0.3},{"start":1}]}"#;
        assert!(heard_of(partial).unwrap().times.is_empty());
        assert_eq!(heard_of(b"{\"words\":[]}"), Err(HearFailure::Broken));
        assert_eq!(heard_of(b"not json"), Err(HearFailure::Broken));
    }
}
