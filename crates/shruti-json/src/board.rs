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
use shruti_core::{Board, BoardSince, Focus, Source, WordKey};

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

/// The board's JSON as text: the same bytes as `board_json(..).to_string()`, written straight
/// out. The reading, most of the board, is written word by word without building a JSON value
/// for each word (REQ-PERF-001).
#[must_use]
pub fn board_json_text(board: &Board, focus: &Focus) -> String {
    let mut out = String::with_capacity(64_usize.saturating_mul(board.items.len().max(16)));
    out.push_str("{\"changedReadings\":");
    out.push_str(&changed_readings_json(board).to_string());
    out.push_str(",\"changesNotMade\":");
    push_values(&mut out, board.unmade.values().map(unmade_json));
    out.push_str(",\"focus\":");
    out.push_str(&focus_json(focus).to_string());
    out.push_str(",\"items\":");
    push_values(&mut out, board.items.iter().map(item_json));
    out.push_str(",\"leftOut\":");
    push_values(&mut out, board.left_out_items().iter().map(item_json));
    out.push_str(",\"questions\":");
    push_values(&mut out, board.questions.values().map(question_json));
    out.push_str(",\"reading\":");
    push_words(&mut out, board, &board.reading());
    out.push_str(",\"spokenOrder\":");
    out.push_str(&spoken_order(board).to_string());
    out.push('}');
    out
}

/// What changed on the board, as text: the same bytes as `board_changes_json(..).to_string()`.
#[must_use]
pub fn board_changes_json_text(changes: &BoardSince, board: &Board, focus: &Focus) -> String {
    let changes = match changes {
        BoardSince::ReadWhole { .. } => {
            return board_changes_json(changes, board, focus).to_string();
        }
        BoardSince::Changes(changes) => changes,
    };
    let mut out = String::new();
    out.push_str("{\"changedReadings\":");
    out.push_str(&changed_readings_json(board).to_string());
    out.push_str(",\"changesNotMade\":");
    push_values(&mut out, board.unmade.values().map(unmade_json));
    out.push_str(",\"focus\":");
    out.push_str(&focus_json(focus).to_string());
    out.push_str(",\"items\":");
    push_values(&mut out, changes.items.iter().map(item_json));
    out.push_str(",\"kind\":\"changes\",\"leftOut\":");
    push_values(&mut out, board.left_out_items().iter().map(item_json));
    out.push_str(",\"questions\":");
    push_values(&mut out, board.questions.values().map(question_json));
    out.push_str(",\"reading\":[");
    for (index, (part, words)) in changes.reading.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"part\":");
        out.push_str(&part.0.to_string());
        out.push_str(",\"words\":");
        push_words(&mut out, board, words);
        out.push('}');
    }
    out.push_str("],\"removed\":");
    push_values(&mut out, changes.removed.iter().map(|id| Value::from(id.0)));
    out.push_str(",\"seq\":");
    out.push_str(&changes.seq.0.to_string());
    out.push_str(",\"since\":");
    out.push_str(&changes.since.0.to_string());
    out.push_str(",\"spokenOrder\":");
    out.push_str(&spoken_order(board).to_string());
    out.push('}');
    out
}

/// The ids of the items in spoken order, as JSON.
fn spoken_order(board: &Board) -> Value {
    let order: Vec<u64> = board
        .items_in_spoken_order()
        .into_iter()
        .map(|item| item.id.0)
        .collect();
    Value::from(order)
}

/// A JSON array of values.
fn push_values(out: &mut String, values: impl Iterator<Item = Value>) {
    out.push('[');
    for (index, value) in values.enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&value.to_string());
    }
    out.push(']');
}

/// `[{ source, text, word }]` of these words, keys in the order `serde_json` writes them.
fn push_words(out: &mut String, board: &Board, words: &[WordKey]) {
    out.push('[');
    for (index, (source, word)) in words.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        match source {
            Source::Part(part) => {
                out.push_str("{\"source\":{\"kind\":\"part\",\"part\":");
                out.push_str(&part.0.to_string());
            }
            Source::Amendment(number) => {
                out.push_str("{\"source\":{\"amendment\":");
                out.push_str(&number.0.to_string());
                out.push_str(",\"kind\":\"amendment\"");
            }
        }
        out.push_str("},\"text\":");
        let text = board.sources.get(*source);
        let spoken = text.and_then(|text| text.words.get(usize::try_from(*word).ok()?));
        let text = spoken.map_or("", |spoken| spoken.as_str());
        out.push_str(&Value::from(text).to_string());
        out.push_str(",\"word\":");
        out.push_str(&word.to_string());
        out.push('}');
    }
    out.push(']');
}

/// `[{ source, word, text }]` in spoken order.
fn reading_json(board: &Board) -> Value {
    words_json(board, board.reading())
}

/// `[{ source, word, text }]` of these words, in their order.
fn words_json(board: &Board, words: Vec<WordKey>) -> Value {
    let words = words.into_iter().map(|(source, word)| {
        let text = board.sources.get(source);
        let spoken = text.and_then(|text| text.words.get(usize::try_from(word).ok()?));
        let text = spoken.map_or("", |spoken| spoken.as_str());
        json!({ "source": source_json(source), "word": word, "text": text })
    });
    Value::Array(words.collect())
}

/// What changed on the board since an event, as `Dictation::board_changes` gives it:
/// `{ kind: "changes", since, seq, items, removed, reading: [{ part, words }], questions,
/// leftOut, focus }`, or `{ kind: "readWhole", seq }` when the event is not one of the
/// dictation's yet. `items` holds the items added or changed, `removed` the ids taken off, and
/// each `reading` entry the words of one phrase, which stand in the place of that phrase's
/// earlier words; `questions`, `leftOut` and `focus` are whole, as in `board_json`.
#[must_use]
pub fn board_changes_json(changes: &BoardSince, board: &Board, focus: &Focus) -> Value {
    let changes = match changes {
        BoardSince::ReadWhole { seq } => return json!({ "kind": "readWhole", "seq": seq.0 }),
        BoardSince::Changes(changes) => changes,
    };
    let reading = changes
        .reading
        .iter()
        .map(|(part, words)| json!({ "part": part.0, "words": words_json(board, words.clone()) }));
    let questions = board.questions.values().map(question_json);
    let left_out = board.left_out_items();
    let order = board
        .items_in_spoken_order()
        .into_iter()
        .map(|item| item.id.0);
    json!({
        "changedReadings": changed_readings_json(board),
        "changesNotMade": board.unmade.values().map(unmade_json).collect::<Vec<Value>>(),
        "kind": "changes",
        "since": changes.since.0,
        "seq": changes.seq.0,
        "items": changes.items.iter().map(item_json).collect::<Vec<Value>>(),
        "removed": changes.removed.iter().map(|id| id.0).collect::<Vec<u64>>(),
        "reading": reading.collect::<Vec<Value>>(),
        "questions": questions.collect::<Vec<Value>>(),
        "leftOut": left_out.iter().map(item_json).collect::<Vec<Value>>(),
        "focus": focus_json(focus),
        "spokenOrder": order.collect::<Vec<u64>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_core::SourceText;
    use shruti_core::{
        BoardChanges, Certainty, Change, FieldId, Item, ItemId, Owner, PartNo, Place, Seq, Span,
        Spoken, WordRange, WordState,
    };

    /// A board with two phrases, an answer standing in the first, words with quotes and a
    /// backslash, an item, and words left out.
    fn board() -> Board {
        let mut board = Board::default();
        board.add_phrase(
            PartNo(0),
            &Spoken::new("a \"quoted\" word".to_owned()),
            false,
        );
        board.add_phrase(
            PartNo(1),
            &Spoken::new("back\\slash and ü".to_owned()),
            true,
        );
        let range = WordRange { start: 1, end: 2 };
        let answer = SourceText::new(&Spoken::new("typed".to_owned()), false, false);
        let source = board.sources.amend(answer.answering(PartNo(0), range));
        if let Some(text) = board.sources.get_mut(shruti_core::Source::Part(PartNo(0))) {
            text.set_state(range, WordState::Replaced);
        }
        let span = Span {
            source,
            words: WordRange { start: 0, end: 1 },
        };
        board.apply_changes(&[Change::Added(Item {
            id: ItemId(0),
            owner: Owner::Engine,
            place: Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            },
            certainty: Certainty::Certain,
            spans: vec![span],
            text: Spoken::new("typed".to_owned()),
            disputes: Vec::new(),
            forms: Vec::new(),
        })]);
        board
    }

    // covers: REQ-PERF-001
    #[test]
    fn the_board_text_is_the_board_value_written_out() {
        let board = board();
        let focus = Focus {
            field: Some(FieldId("notes".to_owned())),
            row: 0,
            only: true,
        };
        let text = board_json_text(&board, &focus);
        assert_eq!(text, board_json(&board, &focus).to_string());
        assert!(text.contains("amendment"), "{text}");
        assert_eq!(
            board_json_text(&Board::default(), &Focus::default()),
            board_json(&Board::default(), &Focus::default()).to_string()
        );
    }

    // covers: REQ-PERF-002
    #[test]
    fn the_changes_text_is_the_changes_value_written_out() {
        let board = board();
        let focus = Focus::default();
        let reading = vec![
            (PartNo(0), board.reading_of(&[PartNo(0)]).remove(0).1),
            (PartNo(1), Vec::new()),
        ];
        let changes = BoardSince::Changes(BoardChanges {
            since: Seq(3),
            seq: Seq(9),
            items: board.items.iter().cloned().collect(),
            removed: vec![ItemId(4), ItemId(7)],
            reading,
        });
        let text = board_changes_json_text(&changes, &board, &focus);
        assert_eq!(
            text,
            board_changes_json(&changes, &board, &focus).to_string()
        );
        let whole = BoardSince::ReadWhole { seq: Seq(9) };
        assert_eq!(
            board_changes_json_text(&whole, &board, &focus),
            r#"{"kind":"readWhole","seq":9}"#
        );
    }
}
