//! The request body: the clip as a WAV file and the form fields around it, as
//! `multipart/form-data`. Built in memory; nothing of it is logged.

use shruti_core::{SampleRate, fnv1a};

/// Bytes of a WAV header for 16-bit mono PCM.
const WAV_HEADER_BYTES: u32 = 44;

/// Bytes per sample.
const SAMPLE_BYTES: u32 = 2;

/// Attempts at a boundary that does not occur in the body; each differs from the last.
const BOUNDARY_ATTEMPTS: u64 = 8;

/// The longest language code sent.
const LANGUAGE_CHARS_MAX: usize = 8;

/// What the server is asked to answer with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// `verbose_json`, with word times when asked.
    Verbose {
        /// Whether `timestamp_granularities[]=word` is sent.
        word_times: bool,
    },
    /// Plain `json`: the text only.
    Plain,
}

/// The form fields beside the sound.
#[derive(Clone, Copy)]
pub(crate) struct Fields<'a> {
    /// The model name.
    pub model: &'a str,
    /// The language code, as the server takes it.
    pub language: &'a str,
    /// The prompt; empty sends none.
    pub prompt: &'a str,
    /// The answer's format.
    pub format: Format,
}

/// A body and the content type that names its boundary.
pub(crate) struct Form {
    /// `multipart/form-data; boundary=…`.
    pub content_type: String,
    /// The bytes.
    pub body: Vec<u8>,
}

/// The clip as a WAV file: 16-bit mono PCM at its rate. `None` when it does not fit in one.
pub(crate) fn wav(sound: &[i16], rate: SampleRate) -> Option<Vec<u8>> {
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

/// The language code a Whisper-style server takes: the part before any region, in lower case.
/// `None` when it is not a code of 2 to 8 letters.
pub(crate) fn language_code(language: &str) -> Option<String> {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    let fits = (2..=LANGUAGE_CHARS_MAX).contains(&primary.len())
        && primary.bytes().all(|byte| byte.is_ascii_alphabetic());
    fits.then(|| primary.to_ascii_lowercase())
}

/// The word list as a prompt: whole words joined with `, `, at most `chars_max` characters.
/// Words with a control character, or too long to fit, are left out.
pub(crate) fn prompt(words: &[String], chars_max: usize) -> String {
    let mut out = String::new();
    let mut used = 0_usize;
    for word in words {
        let word = word.trim();
        if word.is_empty() || word.chars().any(char::is_control) {
            continue;
        }
        let separator = if out.is_empty() { 0 } else { 2 };
        let needed = word.chars().count().saturating_add(separator);
        if used.saturating_add(needed) > chars_max {
            continue;
        }
        if separator > 0 {
            out.push_str(", ");
        }
        out.push_str(word);
        used = used.saturating_add(needed);
    }
    out
}

/// The whole form, with a boundary found in none of its parts. `None` in the rare case that
/// every attempt occurs in the sound.
pub(crate) fn form(fields: &Fields<'_>, wav: &[u8]) -> Option<Form> {
    let seed = fnv1a(wav);
    (0..BOUNDARY_ATTEMPTS)
        .map(|attempt| format!("shruti-{:016x}", seed.rotate_left(8) ^ attempt))
        .find(|boundary| !occurs(wav, boundary.as_bytes()) && !in_fields(fields, boundary))
        .map(|boundary| Form {
            content_type: format!("multipart/form-data; boundary={boundary}"),
            body: body(fields, wav, &boundary),
        })
}

/// The body with this boundary.
fn body(fields: &Fields<'_>, wav: &[u8], boundary: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(wav.len().saturating_add(1_024));
    text_part(&mut out, boundary, ("model", fields.model));
    text_part(&mut out, boundary, ("language", fields.language));
    if !fields.prompt.is_empty() {
        text_part(&mut out, boundary, ("prompt", fields.prompt));
    }
    match fields.format {
        Format::Verbose { word_times } => {
            text_part(&mut out, boundary, ("response_format", "verbose_json"));
            if word_times {
                text_part(&mut out, boundary, ("timestamp_granularities[]", "word"));
            }
        }
        Format::Plain => text_part(&mut out, boundary, ("response_format", "json")),
    }
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n",
    );
    out.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    out.extend_from_slice(wav);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

/// A form of text fields, in order (a name may come more than once), and the clip as a file
/// under `file`, named `file_name`; a boundary is found in none of its parts. `None` in the
/// rare case that every attempt occurs in the sound.
pub(crate) fn multipart(texts: &[(&str, &str)], file: (&str, &str), wav: &[u8]) -> Option<Form> {
    let seed = fnv1a(wav);
    let clean = |boundary: &String| {
        let in_texts = texts
            .iter()
            .any(|(name, value)| name.contains(boundary) || value.contains(boundary));
        !occurs(wav, boundary.as_bytes()) && !in_texts
    };
    let boundary = (0..BOUNDARY_ATTEMPTS)
        .map(|attempt| format!("shruti-{:016x}", seed.rotate_left(8) ^ attempt))
        .find(clean)?;
    let mut body = Vec::with_capacity(wav.len().saturating_add(1_024));
    for field in texts {
        text_part(&mut body, &boundary, *field);
    }
    let (field, file_name) = file;
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    let disposition = format!("form-data; name=\"{field}\"; filename=\"{file_name}\"");
    body.extend_from_slice(format!("Content-Disposition: {disposition}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Some(Form {
        content_type: format!("multipart/form-data; boundary={boundary}"),
        body,
    })
}

/// One text field.
fn text_part(out: &mut Vec<u8>, boundary: &str, (name, value): (&str, &str)) {
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
    );
    out.extend_from_slice(value.as_bytes());
    out.extend_from_slice(b"\r\n");
}

/// Whether the boundary occurs in a text field.
fn in_fields(fields: &Fields<'_>, boundary: &str) -> bool {
    [fields.model, fields.language, fields.prompt]
        .iter()
        .any(|value| value.contains(boundary))
}

/// Whether `needle` occurs in `haystack`.
fn occurs(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_has_its_header_and_samples() {
        let made = wav(&[1, -1], SampleRate(16_000)).unwrap();
        assert_eq!(made.len(), 48);
        assert_eq!(&made[..4], b"RIFF");
        assert_eq!(&made[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(&made[40..44], &4_u32.to_le_bytes());
        assert_eq!(&made[44..], &[1, 0, 255, 255]);
    }

    #[test]
    fn languages_lose_their_region() {
        assert_eq!(language_code("en-GB").as_deref(), Some("en"));
        assert_eq!(language_code("DE").as_deref(), Some("de"));
        assert_eq!(language_code("zz-unknown").as_deref(), Some("zz"));
        assert_eq!(language_code("e"), None);
        assert_eq!(language_code("e1"), None);
    }

    #[test]
    fn the_prompt_is_capped_and_clean() {
        let words = vec![
            "left".to_owned(),
            "a\0b".to_owned(),
            "w".repeat(100),
            "valve".to_owned(),
        ];
        assert_eq!(prompt(&words, 20), "left, valve");
        assert_eq!(prompt(&words, 0), "");
    }

    #[test]
    fn the_form_names_every_field() {
        let fields = Fields {
            model: "small",
            language: "en",
            prompt: "valve",
            format: Format::Verbose { word_times: true },
        };
        let made = form(&fields, b"RIFFdata").unwrap();
        let text = String::from_utf8_lossy(&made.body);
        assert!(
            made.content_type
                .starts_with("multipart/form-data; boundary=shruti-")
        );
        for wanted in [
            "name=\"model\"\r\n\r\nsmall",
            "name=\"language\"\r\n\r\nen",
            "name=\"prompt\"\r\n\r\nvalve",
            "name=\"response_format\"\r\n\r\nverbose_json",
            "name=\"timestamp_granularities[]\"\r\n\r\nword",
            "filename=\"clip.wav\"",
        ] {
            assert!(text.contains(wanted), "{wanted}");
        }
        assert!(text.ends_with("--\r\n"));
    }
}
