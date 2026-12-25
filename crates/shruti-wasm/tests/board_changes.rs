//! Board changes through the binding's JSON (REQ-PERF-002): after every call of a scripted
//! dictation with late answers, a part not heard, an undo, an edit and a placement refused
//! twice, the changes since the last event seen, applied in order to an empty board, give
//! exactly `board()`; so do the changes since event 0. An event not reached yet answers
//! `readWhole`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

#[path = "common/driver.rs"]
mod driver;

use std::collections::BTreeMap;

use serde_json::{Value, json};
use shruti_wasm::Engine;

/// A board kept from `boardChanges` alone, as a page keeps it.
#[derive(Default)]
struct View {
    seq: u64,
    items: BTreeMap<u64, Value>,
    reading: BTreeMap<u64, Vec<Value>>,
    rest: BTreeMap<String, Value>,
}

impl View {
    fn apply(&mut self, changes: &Value) {
        assert_eq!(changes["kind"], "changes", "{changes}");
        for item in changes["items"].as_array().unwrap() {
            self.items
                .insert(item["id"].as_u64().unwrap(), item.clone());
        }
        for id in changes["removed"].as_array().unwrap() {
            self.items.remove(&id.as_u64().unwrap());
        }
        for phrase in changes["reading"].as_array().unwrap() {
            let words = phrase["words"].as_array().unwrap().clone();
            self.reading.insert(phrase["part"].as_u64().unwrap(), words);
        }
        for key in [
            "questions",
            "leftOut",
            "focus",
            "spokenOrder",
            "changedReadings",
            "changesNotMade",
        ] {
            self.rest.insert(key.to_owned(), changes[key].clone());
        }
        self.seq = changes["seq"].as_u64().unwrap();
    }

    fn board(&self) -> Value {
        json!({
            "items": self.items.values().cloned().collect::<Vec<Value>>(),
            "questions": self.rest["questions"],
            "reading": self.reading.values().flatten().cloned().collect::<Vec<Value>>(),
            "leftOut": self.rest["leftOut"],
            "focus": self.rest["focus"],
            "spokenOrder": self.rest["spokenOrder"],
            "changedReadings": self.rest["changedReadings"],
            "changesNotMade": self.rest["changesNotMade"],
        })
    }
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

// covers: REQ-PERF-002
#[test]
fn changes_applied_in_order_give_the_board_after_every_call() {
    let mut view = View::default();
    let mut calls = 0;
    let mut left_out_seen = false;
    let mut driver = driver::Driver::new(|engine: &Engine| {
        calls += 1;
        view.apply(&parsed(&engine.board_changes(view.seq)));
        let board = parsed(&engine.board());
        assert_eq!(view.board(), board, "call {calls}");
        left_out_seen |= board["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["place"]["kind"] == "notPlaced");
        if calls % 25 == 0 {
            let mut fresh = View::default();
            fresh.apply(&parsed(&engine.board_changes(0)));
            assert_eq!(fresh.board(), board, "from event 0 at call {calls}");
        }
    });
    driver.script();
    let engine = &driver.engine;
    let last = parsed(&engine.events(0)).as_array().unwrap().len() as u64;
    for since in [last + 1, u64::MAX] {
        let answer = parsed(&engine.board_changes(since));
        assert_eq!(answer, json!({ "kind": "readWhole", "seq": last }));
    }
    drop(driver);
    assert!(calls > 200, "{calls}");
    assert!(left_out_seen, "the script leaves words not placed");
}
