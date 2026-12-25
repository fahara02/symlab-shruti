//! The board as JSON: `{ items, questions, reading, leftOut, focus, spokenOrder,
//! changesNotMade }`. `items` are
//! by id; `spokenOrder` holds their ids in spoken order, by their first word
//! (`Board::items_in_spoken_order`), the order to show a field's items in. `reading` is every live
//! word in spoken order, answers standing where the words they replaced stood, each word with
//! its source and position, so that a placer can answer a `place` wish with spans of them.
//! `leftOut` holds the "not placed" items the core would make for words nothing holds.
//! `changesNotMade` holds the spoken changes not carried out, whose words stay, each with why;
//! one waiting on a part not heard names it in `waitsFor`. `changedReadings` holds what each
//! carried-out spoken change of a decisive word reads now and read before, to confirm.

use serde_json::{Value, json};
use shruti_core::{Board, Focus, WordRange};

use crate::event::{item_json, question_json, unmade_json};
use crate::shapes::{focus_json, source_json};

/// The board of a dictation and the person's cursor.
#[must_use]
pub fn board_json(board: &Board, focus: &Focus) -> Value {
    let items = board.items.iter().map(item_json);
    let order = board
        .items_in_spoken_order()
        .into_iter()
        .map(|item| item.id.0);
    let questions = board.questions.values().map(question_json);
    let left_out = board.left_out_items();
    json!({
        "items": items.collect::<Vec<Value>>(),
        "questions": questions.collect::<Vec<Value>>(),
        "reading": reading_json(board),
        "leftOut": left_out.iter().map(item_json).collect::<Vec<Value>>(),
        "focus": focus_json(focus),
        "spokenOrder": order.collect::<Vec<u64>>(),
        "changesNotMade": board.unmade.values().map(unmade_json).collect::<Vec<Value>>(),
        "changedReadings": changed_readings_json(board),
    })
}

/// `[{ source, now, was }]`: the readings spoken changes of decisive words made, to confirm.
fn changed_readings_json(board: &Board) -> Value {
    let readings = board.changed_readings().into_iter().map(|reading| {
        json!({
            "source": source_json(reading.source),
            "now": reading.now.as_str(),
            "was": reading.was.as_str(),
        })
    });
    Value::Array(readings.collect())
}

/// `[{ source, word, text }]` in spoken order.
fn reading_json(board: &Board) -> Value {
    let words = board.reading().into_iter().map(|(source, word)| {
        let range = WordRange {
            start: word,
            end: word.saturating_add(1),
        };
        let span = shruti_core::Span {
            source,
            words: range,
        };
        let text = board.sources.text_of(&[span]).unwrap_or_default();
        json!({ "source": source_json(source), "word": word, "text": text })
    });
    Value::Array(words.collect())
}
