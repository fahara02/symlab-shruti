//! A model's own vocabulary, read from its `tokenizer.json` (the Hugging Face format), and the
//! text of a run of token ids. Only decoding is done here, as the model's own decoder says for a
//! byte-fallback BPE vocabulary with word marks: pieces are joined, the word mark `▁` becomes a
//! space, a byte piece such as `<0x0A>` becomes its byte, special tokens are left out, and one
//! leading space is taken off. A special token is one `added_tokens` marks so, or any entry of
//! the vocabulary written as a tag (`<unk>`, `<s>`, `</s>`, `<pad>`, `<<ST_0>>` and the like)
//! that is not a byte piece. Bytes that do not make UTF-8 are a failed job, never U+FFFD.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::protocol::JobFailure;
use crate::worker::engines::LoadError;

/// The mark a piece starts with when it starts a word.
const WORD_MARK: char = '\u{2581}';

/// The most tokens a vocabulary may have: Moonshine's has 32,768.
const TOKENS_MAX: usize = 1 << 20;

/// The largest `tokenizer.json` read, in bytes: Moonshine's is about 2 MB.
const FILE_BYTES_MAX: u64 = 64 << 20;

/// What one token id stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    /// Text, with word marks still in it.
    Text(String),
    /// One byte of UTF-8.
    Byte(u8),
    /// A token that is never written: start, end, unknown, and the like.
    Special,
}

/// The pieces of a vocabulary, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Vocabulary {
    pieces: BTreeMap<usize, Piece>,
}

impl Vocabulary {
    /// Reads the vocabulary of a `tokenizer.json` file.
    pub fn load(path: &str) -> Result<Vocabulary, LoadError> {
        let size = std::fs::metadata(path)
            .map_err(|_| LoadError::NoFile("tokenizer"))?
            .len();
        if size > FILE_BYTES_MAX {
            return Err(LoadError::Refused("tokenizer"));
        }
        let text = std::fs::read_to_string(path).map_err(|_| LoadError::Refused("tokenizer"))?;
        Vocabulary::parse(&text).ok_or(LoadError::Refused("tokenizer"))
    }

    /// The vocabulary of a `tokenizer.json` text; `None` when it is not one.
    fn parse(text: &str) -> Option<Vocabulary> {
        let root: Value = serde_json::from_str(text).ok()?;
        let mut pieces = BTreeMap::new();
        for (piece, id) in root.get("model")?.get("vocab")?.as_object()? {
            let _replaced = pieces.insert(token_id(id)?, piece_of(piece));
        }
        for added in root
            .get("added_tokens")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (id, piece) = added_piece(added)?;
            let _replaced = pieces.insert(id, piece);
        }
        (!pieces.is_empty()).then_some(Vocabulary { pieces })
    }

    /// The text of a run of token ids; ids it does not know are left out.
    ///
    /// # Errors
    ///
    /// [`JobFailure::Error`] when the bytes are not UTF-8: the model gave a broken sequence.
    pub fn text(&self, ids: &[usize]) -> Result<String, JobFailure> {
        let mut bytes = Vec::new();
        for id in ids {
            match self.pieces.get(id) {
                Some(Piece::Text(text)) => {
                    bytes.extend(text.replace(WORD_MARK, " ").into_bytes());
                }
                Some(Piece::Byte(byte)) => bytes.push(*byte),
                Some(Piece::Special) | None => {}
            }
        }
        let text = String::from_utf8(bytes).map_err(|_| JobFailure::Error)?;
        Ok(text.strip_prefix(' ').unwrap_or(&text).to_owned())
    }
}

/// An added token: special ones are never written, others are text.
fn added_piece(added: &Value) -> Option<(usize, Piece)> {
    let id = token_id(added.get("id")?)?;
    let content = added.get("content")?.as_str()?;
    let piece = if added.get("special").and_then(Value::as_bool) == Some(true) {
        Piece::Special
    } else {
        Piece::Text(content.to_owned())
    };
    Some((id, piece))
}

/// A token id from JSON, within [`TOKENS_MAX`].
fn token_id(value: &Value) -> Option<usize> {
    let id = usize::try_from(value.as_u64()?).ok()?;
    (id < TOKENS_MAX).then_some(id)
}

/// The piece a vocabulary entry stands for: `<0xNN>` is a byte, another tag is special, anything
/// else is text.
fn piece_of(entry: &str) -> Piece {
    let byte = entry
        .strip_prefix("<0x")
        .and_then(|rest| rest.strip_suffix('>'))
        .filter(|hex| hex.len() == 2)
        .and_then(|hex| u8::from_str_radix(hex, 16).ok());
    match byte {
        Some(byte) => Piece::Byte(byte),
        None if is_tag(entry) => Piece::Special,
        None => Piece::Text(entry.to_owned()),
    }
}

/// True for an entry written as a tag: `<`, a name without spaces or word marks, `>`.
fn is_tag(entry: &str) -> bool {
    entry
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .is_some_and(|name| {
            !name.is_empty()
                && !name.contains(|letter: char| letter.is_whitespace() || letter == WORD_MARK)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = r#"{
        "added_tokens": [
            {"id": 0, "content": "<unk>", "special": true},
            {"id": 1, "content": "<s>", "special": true},
            {"id": 2, "content": "</s>", "special": true}
        ],
        "model": {"type": "BPE", "vocab": {
            "<unk>": 0, "<s>": 1, "</s>": 2, "<0x0A>": 3, "<0xC3>": 4, "<0xA9>": 5,
            "\u2581the": 6, "\u2581order": 7, "\u2581is": 8, "\u2581caf": 9, "s": 10, ".": 11
        }}
    }"#;

    // covers: REQ-TFLITE-004
    #[test]
    fn pieces_join_into_words_and_special_tokens_are_left_out() {
        let vocabulary = Vocabulary::parse(SMALL).unwrap();
        assert_eq!(
            vocabulary.text(&[1, 6, 7, 10, 8, 11, 2]).unwrap(),
            "the orders is."
        );
    }

    // covers: REQ-TFLITE-004
    #[test]
    fn tags_in_the_vocabulary_are_special_even_when_not_listed_as_added() {
        let only_vocabulary = r#"{"model": {"vocab": {
            "<unk>": 0, "<s>": 1, "</s>": 2, "<pad>": 3, "<<ST_0>>": 4,
            "\u2581order": 5, "<": 6, "\u2581<": 7, "<a b>": 8
        }}}"#;
        let vocabulary = Vocabulary::parse(only_vocabulary).unwrap();
        assert_eq!(vocabulary.text(&[1, 0, 5, 3, 4, 2]).unwrap(), "order");
        assert_eq!(vocabulary.text(&[5, 7, 6]).unwrap(), "order <<");
        assert_eq!(vocabulary.text(&[8]).unwrap(), "<a b>");
    }

    // covers: REQ-TFLITE-004
    #[test]
    fn bytes_that_are_not_utf8_are_a_failed_job() {
        let vocabulary = Vocabulary::parse(SMALL).unwrap();
        assert_eq!(vocabulary.text(&[9, 4]), Err(JobFailure::Error));
        assert_eq!(vocabulary.text(&[5, 6]), Err(JobFailure::Error));
    }

    // covers: REQ-TFLITE-004
    #[test]
    fn byte_pieces_become_utf8_and_unknown_ids_are_dropped() {
        let vocabulary = Vocabulary::parse(SMALL).unwrap();
        assert_eq!(vocabulary.text(&[9, 4, 5, 999, 3]).unwrap(), "caf\u{e9}\n");
        assert_eq!(vocabulary.text(&[]).unwrap(), "");
    }

    #[test]
    fn a_file_that_is_not_a_vocabulary_is_refused() {
        assert_eq!(Vocabulary::parse("{}"), None);
        assert_eq!(Vocabulary::parse("not json"), None);
        assert_eq!(
            Vocabulary::parse(r#"{"model": {"vocab": {"a": 99999999}}}"#),
            None
        );
    }
}
