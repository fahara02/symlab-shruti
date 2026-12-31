//! What goes over the wire to Deepgram and back: the clip as a WAV file, the language and key
//! terms as they are sent, the status and errors of the exchange as a [`HearFailure`], and the
//! JSON answer as text, confidence and word times. Nothing of it is logged.

use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use shruti_core::{Permille, SampleRate, Spoken, WordTime};
use shruti_hear::{Diarized, HearFailure, Heard, HeardTimed, turns_of_labels};

/// Bytes of a WAV header for 16-bit mono PCM.
const WAV_HEADER_BYTES: u32 = 44;

/// Bytes per sample.
const SAMPLE_BYTES: u32 = 2;

/// The shortest and longest language code sent.
const LANGUAGE_CHARS: std::ops::RangeInclusive<usize> = 2..=16;

/// Thousandths in a whole, as a power of ten: seconds to milliseconds, shares to permille.
const THOUSANDTH_DIGITS: i32 = 3;

/// The most a permille holds.
const PERMILLE_MAX: u32 = 1_000;

/// The clip as a WAV file: 16-bit mono PCM at its rate. `None` when it does not fit in one.
pub(super) fn wav(sound: &[i16], rate: SampleRate) -> Option<Vec<u8>> {
    let samples = u32::try_from(sound.len()).ok()?;
    let data_bytes = samples.checked_mul(SAMPLE_BYTES)?;
    let riff_bytes = data_bytes.checked_add(WAV_HEADER_BYTES.checked_sub(8)?)?;
    let byte_rate = rate.0.checked_mul(SAMPLE_BYTES)?;
    let capacity = usize::try_from(data_bytes.checked_add(WAV_HEADER_BYTES)?).ok()?;
    let mut out = Vec::with_capacity(capacity);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_bytes.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.0.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in sound {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    Some(out)
}

/// True when a language code can be sent as Deepgram's `language`: a BCP-47 tag of letters,
/// digits and `-`, starting with a letter, such as `en` or `en-GB`.
pub(super) fn is_language(code: &str) -> bool {
    LANGUAGE_CHARS.contains(&code.len())
        && code
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The key terms sent: at most `count`, at most `chars_max` characters together, each trimmed.
/// Terms empty, with a control character, or too long to fit are left out.
pub(super) fn keyterms(words: &[String], count: usize, chars_max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut used = 0_usize;
    for word in words {
        if out.len() >= count {
            break;
        }
        let term = word.trim();
        if term.is_empty() || term.chars().any(char::is_control) {
            continue;
        }
        let chars = term.chars().count();
        if used.saturating_add(chars) > chars_max {
            continue;
        }
        used = used.saturating_add(chars);
        out.push(term);
    }
    out
}

/// The failure a status other than success stands for.
///
/// A request Deepgram cannot take (400, 413, 415, 422 and other refusals) is refused; a key it
/// does not take, an account out of credit or a server that asks to slow down or fails is out
/// of reach.
pub(super) const fn failure_of_status(status: u16) -> HearFailure {
    match status {
        401..=404 | 429 => HearFailure::Unavailable,
        408 => HearFailure::TimedOut,
        400..=499 => HearFailure::Refused,
        500..=599 => HearFailure::Unavailable,
        _ => HearFailure::Broken,
    }
}

/// The failure an error of the exchange stands for.
pub(super) fn failure_of_error(error: &ureq::Error) -> HearFailure {
    match error {
        ureq::Error::Timeout(_) => HearFailure::TimedOut,
        ureq::Error::Io(io) => failure_of_io(io.kind()),
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Tls(_)
        | ureq::Error::Rustls(_) => HearFailure::Unavailable,
        ureq::Error::Protocol(_)
        | ureq::Error::BodyExceedsLimit(_)
        | ureq::Error::LargeResponseHeader(..)
        | ureq::Error::TooManyRedirects
        | ureq::Error::RedirectFailed => HearFailure::Broken,
        ureq::Error::StatusCode(_)
        | ureq::Error::Http(_)
        | ureq::Error::BadUri(_)
        | ureq::Error::InvalidProxyUrl
        | ureq::Error::Pem(_)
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

/// The first alternative of the first channel: its transcript, its confidence when readable,
/// its word times when every word has one, and each word's speaker (`speaker`, a number from 0,
/// with `speaker_confidence`; given when diarization was asked for) as speaker turns.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON or has no such transcript.
pub(super) fn heard_of(body: &[u8]) -> Result<Diarized, HearFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| HearFailure::Broken)?;
    let first = value
        .pointer("/results/channels/0/alternatives/0")
        .ok_or(HearFailure::Broken)?;
    let text = first
        .get("transcript")
        .and_then(Value::as_str)
        .ok_or(HearFailure::Broken)?;
    let confidence = first.get("confidence").and_then(confidence_of);
    let words = first.get("words").and_then(Value::as_array);
    let times = words.map(|words| word_times(words)).unwrap_or_default();
    let timed = HeardTimed {
        heard: Heard {
            text: Spoken::new(text.trim().to_owned()),
            confidence,
        },
        times,
        provisional: false,
    };
    let labels: Vec<Option<(String, Option<Permille>)>> = words
        .map(|words| words.iter().map(speaker_of).collect())
        .unwrap_or_default();
    let labels: Vec<Option<(&str, Option<Permille>)>> = labels
        .iter()
        .map(|label| label.as_ref().map(|(text, sure)| (text.as_str(), *sure)))
        .collect();
    Ok(Diarized::new(timed).with_turns(turns_of_labels(&labels)))
}

/// A word's speaker as a label (`0`, `1`), with its confidence when readable.
fn speaker_of(word: &Value) -> Option<(String, Option<Permille>)> {
    let speaker = word.get("speaker")?.as_u64()?;
    let confidence = word.get("speaker_confidence").and_then(confidence_of);
    Some((speaker.to_string(), confidence))
}

/// A confidence from 0 to 1 as a permille, rounded down; above 1 is 1.
fn confidence_of(value: &Value) -> Option<Permille> {
    let share = thousandths(&value.as_number()?.to_string())?;
    Permille::new(u16::try_from(share.min(PERMILLE_MAX)).ok()?)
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
    let start_ms = thousandths(&word.get("start")?.as_number()?.to_string())?;
    let end_ms = thousandths(&word.get("end")?.as_number()?.to_string())?;
    Some(WordTime { start_ms, end_ms })
}

/// Whole thousandths in a number written in decimal, such as `1.25` or `3e-6`, rounded down.
/// `None` for a negative number or one too large.
pub(super) fn thousandths(number: &str) -> Option<u32> {
    let (mantissa, exponent) = match number.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (number, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    if whole.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let fraction_digits = i32::try_from(fraction.len()).ok()?;
    let shift = exponent
        .checked_add(THOUSANDTH_DIGITS)?
        .checked_sub(fraction_digits)?;
    let value = scaled(&digits, shift)?;
    u32::try_from(value).ok()
}

/// A run of digits times ten to the power `shift`, rounded down; `None` when too large.
fn scaled(digits: &str, shift: i32) -> Option<u64> {
    if shift >= 0 {
        let scale = 10_u64.checked_pow(shift.unsigned_abs())?;
        return digits.parse::<u64>().ok()?.checked_mul(scale);
    }
    let dropped = usize::try_from(shift.unsigned_abs()).ok()?;
    let kept = digits.len().saturating_sub(dropped);
    let head = digits.get(..kept).unwrap_or_default();
    if head.is_empty() {
        return Some(0);
    }
    head.parse::<u64>().ok()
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
pub(super) fn agent_for(connect_timeout_ms: u64) -> ureq::Agent {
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
        .user_agent(concat!("shruti-setu/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_millis(connect_timeout_ms)))
        .tls_config(tls)
        .build()
        .new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_thousandths() {
        let cases = [
            ("0", Some(0)),
            ("1.25", Some(1_250)),
            ("0.98765", Some(987)),
            ("3e-6", Some(0)),
            ("1.5e1", Some(15_000)),
            ("-1.0", None),
            ("1e20", None),
        ];
        for (number, wanted) in cases {
            assert_eq!(thousandths(number), wanted, "{number}");
        }
    }

    #[test]
    fn languages_and_key_terms_are_cleaned() {
        assert!(is_language("en") && is_language("en-GB") && is_language("zh-Hant"));
        assert!(!is_language("e") && !is_language("1en") && !is_language("en&x=y"));
        let words = [
            "left".to_owned(),
            " ".to_owned(),
            "a\nb".to_owned(),
            "valve".to_owned(),
        ];
        assert_eq!(keyterms(&words, 1, 100), ["left"]);
        assert_eq!(keyterms(&words, 9, 100), ["left", "valve"]);
        assert_eq!(keyterms(&words, 9, 5), ["left"]);
    }
}
