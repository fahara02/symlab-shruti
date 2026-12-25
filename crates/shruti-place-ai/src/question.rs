//! The question put to a model: what the fields are and how they are said, where the cursor is,
//! and the heard words numbered in spoken order, with the JSON schema the answer must follow.
//! The words are those a placer may place (`shruti_place::free_words`, which reads
//! `Board::reading()` and leaves out the person's own words), shown as they were heard.

use serde_json::{Map, Value as Json, json};
use shruti_core::{Board, Dictation, FieldShape, Layout, PlaceWish, Source};
use shruti_place::{Description, Field, Word, free_words};

use crate::answer::VALUE_KEYS;

/// The name of the answer's schema, for providers that ask for one.
pub const SCHEMA_NAME: &str = "placement";

/// What the model is told about its task. The model chooses words by their numbers, it never
/// writes them.
const SYSTEM: &str = "You place the words of a dictation into the fields of a form. \
You never write words of your own: every value is a run of consecutive heard words, given by \
the number of its first word (from) and of its last word (to, included; from equals to for one \
word). Also copy the words of the run into text, exactly as they are numbered, joined by single \
spaces: it is checked against the numbers, and a value whose text differs is dropped. Do not \
correct, complete, translate, reword or reorder words; if a heard word seems wrong, copy it as \
heard or leave it out. Use each heard word at most once. Leave out words marked (in question), \
words that belong to no field and words that only name a field. Set unsure to true when you are \
not sure of the field. Set row to 0 for a field without rows, and to the row number, from 1, \
for a field in rows. Answer with one JSON object only: one key for every field id, each a list \
of values {\"from\", \"to\", \"text\", \"row\", \"unsure\"}; an empty list when nothing \
belongs there.";

/// The question for one placement.
#[derive(Clone, PartialEq)]
pub struct ModelQuestion {
    system: String,
    user: String,
    schema: Json,
    words: usize,
}

impl ModelQuestion {
    /// The standing instructions, for the provider's system prompt.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The fields, the cursor and the numbered heard words. This carries heard text to the
    /// provider: a host sends it only where its text may leave.
    #[must_use]
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The JSON schema of the answer: an object with one key per field, each a list of
    /// `{from, to, text, row, unsure}`; every key required, no other key allowed.
    #[must_use]
    pub fn schema(&self) -> &Json {
        &self.schema
    }

    /// How many heard words are numbered in the question.
    #[must_use]
    pub fn words(&self) -> usize {
        self.words
    }
}

impl std::fmt::Debug for ModelQuestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelQuestion")
            .field("words", &self.words)
            .finish_non_exhaustive()
    }
}

/// The question for the dictation as it stands, and the free words it numbers, in order (word
/// `n` of the question is `words[n - 1]`); `None` when no word is free to place.
pub(crate) fn question(
    dictation: &Dictation,
    description: &Description,
    wish: &PlaceWish,
) -> Option<(ModelQuestion, Vec<Word>)> {
    let board = dictation.board();
    let words = free_words(board);
    if words.is_empty() {
        return None;
    }
    let layout = dictation.settings().layout();
    let mut user = fields_text(description, layout);
    user.push_str(&cursor_text(dictation));
    if wish.refused.is_some() {
        user.push_str(
            "The last placement was refused by the checker. Give only runs of heard words by \
             their numbers, each word once, rows as the fields allow.\n",
        );
    }
    user.push_str(&words_text(board, &words));
    let question = ModelQuestion {
        system: SYSTEM.to_owned(),
        user,
        schema: schema(description),
        words: words.len(),
    };
    Some((question, words))
}

/// One line per field: its id, whether it has rows, how it is said, its terms.
fn fields_text(description: &Description, layout: &Layout) -> String {
    let mut text = String::from("Fields, in page order:\n");
    for field in description.fields() {
        text.push_str("- ");
        text.push_str(&field.id.0);
        if layout.shape(&field.id) == Some(FieldShape::InRows) {
            text.push_str(" (in rows, row from 1)");
        }
        text.push_str(&said_text(field));
        text.push('\n');
    }
    text
}

/// How a field is said and the words that point to it.
fn said_text(field: &Field) -> String {
    let quoted = |phrases: &[Vec<String>]| -> String {
        let all: Vec<String> = phrases
            .iter()
            .map(|words| Json::String(words.join(" ")).to_string())
            .collect();
        all.join(", ")
    };
    let mut text = String::new();
    if !field.headings.is_empty() {
        text.push_str(": said as ");
        text.push_str(&quoted(&field.headings));
    }
    if !field.terms.is_empty() {
        text.push_str("; terms ");
        text.push_str(&quoted(&field.terms));
    }
    text
}

/// Where the person's cursor is.
fn cursor_text(dictation: &Dictation) -> String {
    let focus = &dictation.durable().focus;
    match &focus.field {
        None => "Cursor: none.\n".to_owned(),
        Some(field) => {
            let only = if focus.only {
                " Everything goes there until it moves."
            } else {
                " Words that fit no field may go there, unsure."
            };
            format!("Cursor: {}, row {}.{only}\n", field.0, focus.row)
        }
    }
}

/// The heard words, numbered from 1, each on its own line.
fn words_text(board: &Board, words: &[Word]) -> String {
    let mut text = String::from("Heard words, numbered in spoken order:\n");
    for (number, word) in (1_u64..).zip(words) {
        let heard = heard_word(board, word).unwrap_or_default();
        let doubt = if in_question(board, word) {
            " (in question)"
        } else {
            ""
        };
        text.push_str(&format!("{number}\t{heard}{doubt}\n"));
    }
    text
}

/// A word as it was heard.
pub(crate) fn heard_word<'a>(board: &'a Board, word: &Word) -> Option<&'a str> {
    let source = board.sources.get(word.source)?;
    let index = usize::try_from(word.index).ok()?;
    source.words.get(index).map(shruti_core::Spoken::as_str)
}

/// True when the word is held by an open question.
pub(crate) fn in_question(board: &Board, word: &Word) -> bool {
    board.questions.values().any(|question| {
        word.source == Source::Part(question.part)
            && (question.words.start..question.words.end).contains(&word.index)
    })
}

/// The answer's schema: every field a required key, a list of values each. The numbers carry
/// no `minimum`, which not every provider's structured output takes; they are checked on reading.
fn schema(description: &Description) -> Json {
    let value = json!({
        "type": "object",
        "properties": {
            "from": { "type": "integer" },
            "to": { "type": "integer" },
            "text": { "type": "string" },
            "row": { "type": "integer" },
            "unsure": { "type": "boolean" }
        },
        "required": VALUE_KEYS,
        "additionalProperties": false
    });
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in description.fields() {
        let list = json!({ "type": "array", "items": value.clone() });
        let _previous = properties.insert(field.id.0.clone(), list);
        required.push(Json::String(field.id.0.clone()));
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}
