//! A scripted dictation driven through the binding's engine, with a check after every call: 60
//! phrases placed by the rule placer, two parts whose hearings are answered late and out of
//! order, a hearing that fails (the part is not heard), an undo, an edit by the person, a
//! placement refused twice (the core leaves the words not placed), and a change of focus. It
//! uses only the engine's API of 0.1.0, so the same script runs on the release before.

use serde_json::{Value, json};
use shruti_wasm::Engine;

pub const SETTINGS: &str = r#"{ "language": "en", "liveWords": false,
    "languages": [{ "code": "en", "scripts": ["latin"],
        "decisive": ["left", "right", "no", "not"] }],
    "recognisers": [{ "name": "local" }],
    "layout": { "fields": [
        { "id": "windows" }, { "id": "pumps" },
        { "id": "panes", "fields": [{ "id": "pane" }, { "id": "size" }] }
    ] } }"#;

pub const FIELDS: &str = r#"{ "fields": [
    { "id": "windows", "title": "Windows", "terms": ["window", "glass", "frame"] },
    { "id": "pumps", "title": "Pumps", "terms": ["pump", "flow", "valve"] },
    { "id": "pane", "title": "Pane", "terms": ["pane"] },
    { "id": "size", "title": "Size", "terms": ["wide", "tall"] }
] }"#;

const PHRASES: [&str; 6] = [
    "the glass in the second window is cracked.",
    "Pumps. flow at the left pump is low today.",
    "the frame near the door is bent badly.",
    "a valve on the pump leaks a little.",
    "the pane is about one metre wide.",
    "nothing else to add for this one now.",
];

pub struct Driver<F: FnMut(&Engine)> {
    pub engine: Engine,
    at: u64,
    part: u32,
    place: Option<Value>,
    after: F,
}

fn wish_of(step: &Value, kind: &str) -> Option<Value> {
    let wishes = step["wishes"].as_array()?;
    wishes.iter().find(|wish| wish["kind"] == kind).cloned()
}

impl<F: FnMut(&Engine)> Driver<F> {
    pub fn new(after: F) -> Self {
        let (engine, _) = Engine::start(SETTINGS, 0).unwrap();
        let mut driver = Driver {
            engine,
            at: 0,
            part: 0,
            place: None,
            after,
        };
        (driver.after)(&driver.engine);
        driver
    }

    pub fn run(&mut self, command: &Value) -> Value {
        self.at += 100;
        let text = self.engine.step(self.at, &command.to_string()).unwrap();
        let step: Value = serde_json::from_str(&text).unwrap();
        if let Some(place) = wish_of(&step, "place") {
            self.place = Some(place);
        }
        (self.after)(&self.engine);
        step
    }

    /// Sends a part's sound and cut; returns its hear wish.
    fn cut(&mut self) -> Value {
        let part = self.part;
        self.part += 1;
        let start = u64::from(part) * 100_000;
        let pcm: Vec<i64> = (1..=16_000).map(|sample| (sample % 300) | 1).collect();
        self.run(
            &json!({ "kind": "sound", "part": part, "partStart": start, "offset": 0,
            "pcm": pcm }),
        );
        let cut = self.run(&json!({ "kind": "cut", "part": part, "partStart": start,
            "length": 16_000 }));
        wish_of(&cut, "hear").expect("a hear wish")
    }

    fn hear(&mut self, wish: &Value, text: &str) {
        self.run(&json!({ "kind": "result", "wish": wish["id"],
            "answer": { "kind": "heard", "text": text } }));
    }

    fn place_by_rules(&mut self) {
        let Some(wish) = self.place.take() else {
            return;
        };
        let answer = self
            .engine
            .place_by_rules(&wish.to_string(), FIELDS)
            .unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        self.run(&json!({ "kind": "result", "wish": wish["id"], "answer": answer }));
    }

    fn place_wrongly(&mut self) {
        let wish = self.place.take().expect("a place wish");
        let answer = json!({ "kind": "placed", "items": [{ "place": { "kind": "notPlaced" },
            "spans": [{ "source": { "kind": "part", "part": 0 },
                "words": { "start": 0, "end": 999 } }] }] });
        self.run(&json!({ "kind": "result", "wish": wish["id"], "answer": answer }));
    }

    /// The whole script.
    pub fn script(&mut self) {
        for index in 0..60 {
            let hear = self.cut();
            self.hear(&hear, PHRASES[index % PHRASES.len()]);
            self.place_by_rules();
        }
        // Two parts heard late and out of order: the second waits for the first.
        let first = self.cut();
        let second = self.cut();
        self.hear(&second, "the pump is quiet now.");
        self.hear(&first, "two panes are cracked.");
        self.place_by_rules();
        // A hearing that fails: the part is not heard, the next one goes on.
        let failing = self.cut();
        self.run(&json!({ "kind": "result", "wish": failing["id"],
            "answer": { "kind": "failed", "why": "error" } }));
        let hear = self.cut();
        self.hear(&hear, "the frame is bent.");
        self.place_by_rules();
        // An undo and an edit by the person.
        self.run(&json!({ "kind": "undo" }));
        self.place_by_rules();
        let board: Value = serde_json::from_str(&self.engine.board()).unwrap();
        let first_item = board["items"][0]["id"].clone();
        self.run(&json!({ "kind": "edited", "items": [first_item] }));
        self.place_by_rules();
        // A placement refused twice: the core leaves the words not placed itself.
        self.run(&json!({ "kind": "focus", "field": "size", "row": 1 }));
        let hear = self.cut();
        self.hear(&hear, "about two metres wide.");
        self.place_wrongly();
        self.place_wrongly();
        let hear = self.cut();
        self.hear(&hear, "the window is fine.");
        self.place_by_rules();
        self.run(&json!({ "kind": "stop", "nextPart": self.part }));
        self.place_by_rules();
    }
}
