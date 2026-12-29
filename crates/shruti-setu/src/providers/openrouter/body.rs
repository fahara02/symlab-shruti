//! The request bodies: the clip as a base64 WAV file, the fixed transcription instruction for a
//! chat model, and the JSON around them. Built in memory; nothing of them is logged.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use shruti_core::SampleRate;

use super::settings::KEYTERM_CHARS_MAX;

/// Bytes of a WAV header for 16-bit mono PCM.
const WAV_HEADER_BYTES: u32 = 44;
/// Bytes per sample.
const SAMPLE_BYTES: u32 = 2;
/// The longest primary language code taken.
const LANGUAGE_CHARS_MAX: usize = 8;

/// English names of language codes, for the instruction to a chat model. A code not here is
/// named by its code alone.
const LANGUAGE_NAMES: [(&str, &str); 40] = [
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("kn", "Kannada"),
    ("ko", "Korean"),
    ("ml", "Malayalam"),
    ("mr", "Marathi"),
    ("ms", "Malay"),
    ("ne", "Nepali"),
    ("nl", "Dutch"),
    ("no", "Norwegian"),
    ("pa", "Punjabi"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("tr", "Turkish"),
    ("ur", "Urdu"),
    ("zh", "Chinese"),
];

/// The language of one clip: its code as asked, its primary code and its name.
pub(crate) struct Language {
    /// The code as asked, such as `bn-BD`.
    pub asked: String,
    /// The primary code in lower case, such as `bn`: what the transcription interface takes.
    pub primary: String,
    /// Its English name, when known.
    pub name: Option<&'static str>,
}

impl Language {
    /// The language of a code; `None` when its primary part is not 2 to 8 letters, or the
    /// whole holds more than letters, digits, `-` and `_`.
    pub(crate) fn of(code: &str) -> Option<Language> {
        let primary = code.split(['-', '_']).next().unwrap_or_default();
        let fits = (2..=LANGUAGE_CHARS_MAX).contains(&primary.len())
            && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
            && code.len() <= TEXT_CODE_MAX
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        let primary = fits.then(|| primary.to_ascii_lowercase())?;
        let name = LANGUAGE_NAMES
            .iter()
            .find(|(known, _)| *known == primary)
            .map(|(_, name)| *name);
        Some(Language {
            asked: code.to_owned(),
            primary,
            name,
        })
    }

    /// How the instruction names it: `Bengali (language code bn-BD)`.
    fn named(&self) -> String {
        match self.name {
            Some(name) => format!("{name} (language code {})", self.asked),
            None => format!("the language with code {}", self.asked),
        }
    }
}

/// The longest whole language code taken.
const TEXT_CODE_MAX: usize = 35;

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

/// The key terms sent: trimmed, without control characters or terms longer than
/// [`KEYTERM_CHARS_MAX`], at most `max` of them, in their order.
pub(crate) fn keyterms(words: &[String], max: usize) -> Vec<&str> {
    words
        .iter()
        .map(|word| word.trim())
        .filter(|word| {
            !word.is_empty()
                && word.chars().count() <= KEYTERM_CHARS_MAX
                && !word.chars().any(char::is_control)
        })
        .take(max)
        .collect()
}

/// The fixed instruction to a chat model: hear verbatim in the named language, write only the
/// transcript, translate nothing; the key terms as spelling hints.
pub(crate) fn instruction(language: &Language, terms: &[&str]) -> String {
    let named = language.named();
    let mut out = format!(
        "Transcribe the speech in this audio verbatim. The speech is in {named}. \
         Write the transcript in that language only, exactly as spoken: do not translate, \
         summarise, correct or complete it. Output only the transcript, with no commentary, \
         no labels, no quotation marks and no notes."
    );
    if !terms.is_empty() {
        out.push_str(
            "\n\nSpelling hints: if any of these words or phrases is spoken, spell it as \
             written here. Do not add any of them unless it is spoken.\n",
        );
        for term in terms {
            out.push_str("- ");
            out.push_str(term);
            out.push('\n');
        }
    }
    out
}

/// The body to the chat interface: the instruction and the clip in one user message,
/// temperature 0, no streaming.
pub(crate) fn chat_body(model: &str, instruction: &str, wav: &[u8]) -> Vec<u8> {
    let body = json!({
        "model": model,
        "temperature": 0,
        "stream": false,
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": instruction },
                { "type": "input_audio", "input_audio": audio(wav) },
            ],
        }],
    });
    body.to_string().into_bytes()
}

/// The body to the transcription interface: the clip, the primary language code, the key
/// terms when there are any, temperature 0, plain `json`.
pub(crate) fn transcription_body(
    model: &str,
    language: &Language,
    terms: &[&str],
    wav: &[u8],
) -> Vec<u8> {
    let mut body = json!({
        "model": model,
        "language": language.primary,
        "temperature": 0,
        "response_format": "json",
        "input_audio": audio(wav),
    });
    if let Some(fields) = body.as_object_mut().filter(|_| !terms.is_empty()) {
        let _old = fields.insert("keyterms".to_owned(), json!(terms));
    }
    body.to_string().into_bytes()
}

/// The clip as an `input_audio` object: base64 data, `wav` format.
fn audio(wav: &[u8]) -> Value {
    json!({ "data": STANDARD.encode(wav), "format": "wav" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_named_and_checked() {
        let language = Language::of("bn-BD").unwrap();
        assert_eq!(language.primary, "bn");
        assert!(instruction(&language, &[]).contains("Bengali (language code bn-BD)"));
        let unknown = Language::of("xq").unwrap();
        assert!(instruction(&unknown, &[]).contains("the language with code xq"));
        assert!(Language::of("e").is_none());
        assert!(Language::of("en GB").is_none());
    }

    #[test]
    fn key_terms_are_cut_and_clean() {
        let words = vec![
            " valve ".to_owned(),
            "a\nb".to_owned(),
            "w".repeat(101),
            "gear".to_owned(),
            "pump".to_owned(),
        ];
        assert_eq!(keyterms(&words, 2), vec!["valve", "gear"]);
        assert!(keyterms(&words, 0).is_empty());
    }

    #[test]
    fn a_wav_has_its_header() {
        let made = wav(&[1, -1], SampleRate(16_000)).unwrap();
        assert_eq!(made.len(), 48);
        assert_eq!(&made[..4], b"RIFF");
        assert_eq!(&made[44..], &[1, 0, 255, 255]);
    }
}
