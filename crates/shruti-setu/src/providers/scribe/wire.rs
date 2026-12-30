//! What goes over the wire: the clip as a WAV file in a `multipart/form-data` body with the
//! fields the service takes, and its answer read back as text and word times. Nothing of either
//! is logged.

use std::io::ErrorKind;

use serde_json::Value;
use shruti_core::{SampleRate, Spoken, WordTime, fnv1a};
use shruti_hear::{Diarized, HearFailure, Heard, HeardTimed, turns_of_labels};

/// Bytes of a WAV header for 16-bit mono PCM.
const WAV_HEADER_BYTES: u32 = 44;

/// Bytes per sample.
const SAMPLE_BYTES: u32 = 2;

/// Attempts at a boundary that does not occur in the body.
const BOUNDARY_ATTEMPTS: u64 = 8;

/// The longest key term the service takes, in characters.
const KEYTERM_CHARS_MAX: usize = 50;

/// The most words in one key term.
const KEYTERM_WORDS_MAX: usize = 5;

/// Characters the service refuses in a key term.
const KEYTERM_REFUSED: [char; 7] = ['<', '>', '{', '}', '[', ']', '\\'];

/// Milliseconds in a second, as a power of ten.
const MILLISECOND_DIGITS: i32 = 3;

/// A body and the content type that names its boundary.
pub(super) struct Form {
    /// `multipart/form-data; boundary=…`.
    pub content_type: String,
    /// The bytes.
    pub body: Vec<u8>,
}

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

/// The language code the service takes (ISO 639-1 or 639-3): the part before any region, in
/// lower case. `None` when it is not 2 or 3 letters.
pub(super) fn language_code(language: &str) -> Option<String> {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    let fits =
        (2..=3).contains(&primary.len()) && primary.bytes().all(|byte| byte.is_ascii_alphabetic());
    fits.then(|| primary.to_ascii_lowercase())
}

/// The key terms the service takes, in order, at most `most`: trimmed, not empty, at most 50
/// characters and 5 words, with no character it refuses. Others are left out.
pub(super) fn keyterms(words: &[String], most: usize) -> Vec<&str> {
    words
        .iter()
        .map(|word| word.trim())
        .filter(|term| {
            !term.is_empty()
                && term.chars().count() <= KEYTERM_CHARS_MAX
                && term.split_whitespace().count() <= KEYTERM_WORDS_MAX
                && !term.contains(KEYTERM_REFUSED)
                && !term.chars().any(char::is_control)
        })
        .take(most)
        .collect()
}

/// The clip's file: a WAV of its samples, or a Sankshep part's Ogg file as the client made it.
pub(super) struct SoundFile<'a> {
    /// Its file name in the form.
    pub name: &'static str,
    /// Its MIME type.
    pub content_type: &'static str,
    /// Its bytes.
    pub bytes: &'a [u8],
}

/// A form of text fields, in order (a name may come more than once), and the clip as the file
/// `file`; its boundary occurs in none of its parts. `None` in the rare case that every attempt
/// occurs in the sound.
pub(super) fn multipart(texts: &[(&str, &str)], file: &SoundFile<'_>) -> Option<Form> {
    let wav = file.bytes;
    let seed = fnv1a(wav);
    let clean = |boundary: &String| {
        let in_texts = texts.iter().any(|(_, value)| value.contains(boundary));
        !occurs(wav, boundary.as_bytes()) && !in_texts
    };
    let boundary = (0..BOUNDARY_ATTEMPTS)
        .map(|attempt| format!("setu-{:016x}", seed.rotate_left(8) ^ attempt))
        .find(clean)?;
    let mut body = Vec::with_capacity(wav.len().saturating_add(4_096));
    for (name, value) in texts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        let disposition = format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n");
        body.extend_from_slice(disposition.as_bytes());
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    let disposition = format!(
        "Content-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\n",
        file.name
    );
    body.extend_from_slice(disposition.as_bytes());
    body.extend_from_slice(format!("Content-Type: {}\r\n\r\n", file.content_type).as_bytes());
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Some(Form {
        content_type: format!("multipart/form-data; boundary={boundary}"),
        body,
    })
}

/// Whether `needle` occurs in `haystack`.
fn occurs(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// The failure a status other than success stands for: a key not taken, a wrong address, a
/// service that asks to slow down or a server error is the service out of reach; any other
/// refusal is of this request.
pub(super) const fn failure_of_status(status: u16) -> HearFailure {
    match status {
        401 | 403 | 404 | 429 => HearFailure::Unavailable,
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
    if matches!(kind, ErrorKind::TimedOut | ErrorKind::WouldBlock) {
        HearFailure::TimedOut
    } else if SERVER_GONE.contains(&kind) {
        HearFailure::Unavailable
    } else {
        HearFailure::Error
    }
}

/// The text of an answer, the time of each word when every word has one, and the speaker of
/// each word (`speaker_id`, given when diarization was asked for) as speaker turns. Items that
/// are not words (spacing, sound events) carry no time and no turn. No confidence is given: the
/// service's `language_probability` is about the language, which is forced, not about the words.
///
/// # Errors
///
/// [`HearFailure::Broken`] when the answer is not JSON or has no `text`.
pub(super) fn heard_of(body: &[u8]) -> Result<Diarized, HearFailure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| HearFailure::Broken)?;
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .ok_or(HearFailure::Broken)?;
    let items = value.get("words").and_then(Value::as_array);
    let times = items.map(|words| word_times(words)).unwrap_or_default();
    // With the items given, the text is their words and spacing only: a sound event (a tag
    // such as a cough or noise) is never heard as words, and a clip of only events is empty.
    let text = items.map_or_else(|| text.to_owned(), |words| spoken_only(words));
    let timed = HeardTimed {
        heard: Heard {
            text: Spoken::new(text.trim().to_owned()),
            confidence: None,
        },
        times,
        provisional: false,
    };
    let labels: Vec<Option<(&str, Option<shruti_core::Permille>)>> = items
        .map(|items| words_only(items).map(speaker_of).collect())
        .unwrap_or_default();
    Ok(Diarized::new(timed).with_turns(turns_of_labels(&labels)))
}

/// The items of type `word`, in order (an item with no type counts as a word).
fn words_only(items: &[Value]) -> impl Iterator<Item = &Value> {
    items.iter().filter(|item| {
        item.get("type")
            .and_then(Value::as_str)
            .is_none_or(|kind| kind == "word")
    })
}

/// A word's speaker label (`speaker_id`), with no confidence: the service gives none.
fn speaker_of(word: &Value) -> Option<(&str, Option<shruti_core::Permille>)> {
    word.get("speaker_id")
        .and_then(Value::as_str)
        .map(|label| (label, None))
}

/// The text of the items that are words or spacing, in order.
fn spoken_only(items: &[Value]) -> String {
    items
        .iter()
        .filter(|item| {
            item.get("type")
                .and_then(Value::as_str)
                .is_none_or(|kind| kind == "word" || kind == "spacing")
        })
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect()
}

/// The time of every item of type `word`, or none when one of them has no readable time.
fn word_times(items: &[Value]) -> Vec<WordTime> {
    words_only(items)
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
fn milliseconds(seconds: &str) -> Option<u32> {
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

    #[test]
    fn a_sound_event_is_never_heard_as_words() {
        let body = br#"{"text":"(engine hum) Stop","words":[
            {"text":"(engine hum)","type":"audio_event","start":0.0,"end":0.4},
            {"text":" ","type":"spacing","start":0.4,"end":0.41},
            {"text":"Stop","type":"word","start":0.41,"end":0.8}]}"#;
        let heard = heard_of(body).unwrap().timed;
        assert_eq!(heard.heard.text.as_str(), "Stop");
        let only = br#"{"text":"(engine hum)","words":[
            {"text":"(engine hum)","type":"audio_event","start":0.0,"end":0.36}]}"#;
        assert_eq!(heard_of(only).unwrap().timed.heard.text.as_str(), "");
    }
    use super::*;

    #[test]
    fn seconds_become_milliseconds() {
        for (seconds, wanted) in [
            ("0", Some(0)),
            ("1.25", Some(1_250)),
            ("1.2345", Some(1_234)),
            ("3e-6", Some(0)),
            ("-1.0", None),
            ("1e20", None),
        ] {
            assert_eq!(milliseconds(seconds), wanted, "{seconds}");
        }
    }

    #[test]
    fn languages_and_key_terms_are_made_fit() {
        assert_eq!(language_code("en-GB").as_deref(), Some("en"));
        assert_eq!(language_code("ENG").as_deref(), Some("eng"));
        assert_eq!(language_code("e1"), None);
        assert_eq!(language_code("abcd"), None);
        let words = vec![
            " valve ".to_owned(),
            "a [b]".to_owned(),
            "one two three four five six".to_owned(),
            "w".repeat(51),
            "pump".to_owned(),
            "gauge".to_owned(),
        ];
        assert_eq!(keyterms(&words, 2), vec!["valve", "pump"]);
    }

    #[test]
    fn spacing_carries_no_time() {
        let body = br#"{"text":"No water","words":[
            {"text":"No","type":"word","start":0.0,"end":0.3},
            {"text":" ","type":"spacing","start":0.3,"end":0.31},
            {"text":"water","type":"word","start":0.31,"end":0.9}]}"#;
        let heard = heard_of(body).unwrap().timed;
        assert_eq!(heard.times.len(), 2);
        assert_eq!(
            heard.times[1],
            WordTime {
                start_ms: 310,
                end_ms: 900
            }
        );
        assert_eq!(heard_of(b"{}"), Err(HearFailure::Broken));
    }

    // covers: REQ-SPEAKERS-002
    #[test]
    fn each_words_speaker_becomes_a_turn() {
        let body = br#"{"text":"No water here","words":[
            {"text":"No","type":"word","start":0.0,"end":0.3,"speaker_id":"speaker_0"},
            {"text":" ","type":"spacing","start":0.3,"end":0.31,"speaker_id":"speaker_0"},
            {"text":"water","type":"word","start":0.31,"end":0.9,"speaker_id":"speaker_0"},
            {"text":" ","type":"spacing","start":0.9,"end":0.91,"speaker_id":"speaker_1"},
            {"text":"here","type":"word","start":0.91,"end":1.2,"speaker_id":"speaker_1"}]}"#;
        let heard = heard_of(body).unwrap();
        let turns: Vec<(u32, u32, &str)> = heard
            .turns
            .iter()
            .map(|turn| (turn.from_word, turn.to_word, turn.label.as_str()))
            .collect();
        assert_eq!(turns, vec![(0, 1, "speaker_0"), (2, 2, "speaker_1")]);
    }
}
