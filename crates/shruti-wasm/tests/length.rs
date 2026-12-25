//! Cost per phrase as a dictation grows: 300 parts of about 8 heard words each, every wish
//! answered, every place wish answered by the rule placer. Each stage of a phrase is timed both
//! as the core's own (`Dictation::step`, `RulePlacer::propose`, `board_json`) and through the
//! binding's JSON path (`Engine`), and the average of each stage is shown at 10, 100 and 300
//! parts. Not part of the check; run with
//! `cargo test --release -p shruti-wasm --test length -- --ignored --nocapture`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::float_arithmetic,
    clippy::print_stdout,
    clippy::too_many_lines,
    missing_docs,
    unused_results
)]

use std::time::Instant;

use serde_json::{Value, json};
use shruti_core::{
    Command, Dictation, Frame, PartNo, SampleOffset, Samples, Settings, Spoken, Step, TimeMs, Wish,
    WishAnswer, WishId,
};
use shruti_json::{board_changes_json_text, board_json, board_json_text, parse, read_settings};
use shruti_place::{Description, DescriptionDraft, FieldDescription, RulePlacer};
use shruti_wasm::{Engine, SoundFrame};

/// Parts in the longest run, and the points at which the averages are shown.
const PARTS: usize = 300;
const AT: [usize; 3] = [10, 100, 300];
/// Parts averaged at each point: those just before it.
const WINDOW: usize = 10;
/// One second of sound per part, in frames of 100 ms.
const FRAMES: usize = 10;
const FRAME: usize = 1_600;

const PHRASES: [&str; 6] = [
    "the glass in the second window is cracked.",
    "flow at the left pump is low today.",
    "the frame near the door is bent badly.",
    "a valve on the pump leaks a little.",
    "the pane is about one metre wide.",
    "nothing else to add for this one now.",
];

fn settings() -> String {
    json!({
        "language": "en", "liveWords": false,
        "languages": [{ "code": "en", "scripts": ["latin"],
            "decisive": ["left", "right", "no", "not"] }],
        "recognisers": [{ "name": "local" }],
        "limits": { "partsMax": 10_000 },
        "layout": { "fields": [
            { "id": "windows" }, { "id": "pumps" },
            { "id": "panes", "fields": [{ "id": "pane" }, { "id": "size" }] },
        ] },
    })
    .to_string()
}

fn field(id: &str, title: &str, terms: &[&str]) -> FieldDescription {
    FieldDescription {
        id: id.to_owned(),
        title: title.to_owned(),
        other_names: Vec::new(),
        terms: terms.iter().map(|term| (*term).to_owned()).collect(),
    }
}

fn description() -> DescriptionDraft {
    DescriptionDraft {
        fields: vec![
            field("windows", "Windows", &["window", "glass", "frame"]),
            field("pumps", "Pumps", &["pump", "flow", "valve"]),
            field("pane", "Pane", &["pane"]),
            field("size", "Size", &["wide", "tall"]),
        ],
    }
}

fn description_json() -> String {
    let fields = description().fields.into_iter().map(|field| {
        json!({ "id": field.id, "title": field.title, "otherNames": field.other_names,
            "terms": field.terms })
    });
    json!({ "fields": fields.collect::<Vec<Value>>() }).to_string()
}

/// Microseconds of each stage of one phrase.
#[derive(Clone, Copy, Default)]
struct Phrase {
    sound: f64,
    cut: f64,
    heard: f64,
    propose: f64,
    placed: f64,
    board: f64,
    changes: f64,
}

impl Phrase {
    fn step(&self) -> f64 {
        self.sound + self.cut + self.heard + self.placed
    }
}

fn micros(began: Instant) -> f64 {
    began.elapsed().as_secs_f64() * 1e6
}

fn pcm(part: usize) -> Vec<i16> {
    (0..FRAME * FRAMES)
        .map(|index| ((index as i16).wrapping_mul(31)).wrapping_add(part as i16) | 1)
        .collect()
}

fn hear_id(steps: &[&Step]) -> WishId {
    let wishes = steps.iter().flat_map(|step| step.wishes.iter());
    let mut found = wishes.filter_map(|wish| match wish {
        Wish::Hear(hear) => Some(hear.id),
        Wish::ReadLive(_) | Wish::Place(_) | Wish::Forget(_) => None,
    });
    found.next().expect("a hear wish")
}

fn place_id(step: &Step) -> Option<WishId> {
    step.wishes.iter().find_map(|wish| match wish {
        Wish::Place(place) => Some(place.id),
        Wish::Hear(_) | Wish::ReadLive(_) | Wish::Forget(_) => None,
    })
}

/// The core's own path.
fn run_core() -> Vec<Phrase> {
    let text = settings();
    let draft = read_settings(&parse(&text, "settings").unwrap(), "settings").unwrap();
    let settings = Settings::check(&draft).unwrap();
    let placer = RulePlacer::new(Description::check(&description(), &settings).unwrap());
    let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
    let mut at = 0;
    let mut seq = shruti_core::Seq(0);
    let mut out = Vec::with_capacity(PARTS);
    for part in 0..PARTS {
        let mut phrase = Phrase::default();
        let start = part as u64 * 100_000;
        let sound = pcm(part);
        let mut steps = Vec::new();
        for (index, chunk) in sound.chunks(FRAME).enumerate() {
            at += 100;
            let frame = Frame {
                part: PartNo(part as u32),
                part_start: SampleOffset(start),
                offset: Samples((index * FRAME) as u64),
                pcm: chunk.to_vec(),
            };
            let began = Instant::now();
            steps.push(dictation.step(TimeMs(at), &Command::Sound(frame)));
            phrase.sound += micros(began);
        }
        let cut = Command::Cut {
            part: PartNo(part as u32),
            part_start: SampleOffset(start),
            length: Samples((FRAME * FRAMES) as u64),
            voiced: true,
        };
        let began = Instant::now();
        steps.push(dictation.step(TimeMs(at), &cut));
        phrase.cut = micros(began);
        let hear = hear_id(&steps.iter().collect::<Vec<_>>());
        at += 300;
        let answer = WishAnswer::Heard {
            text: Spoken::new(PHRASES[part % PHRASES.len()].to_owned()),
            confidence: None,
            provisional: false,
        };
        let began = Instant::now();
        let heard = dictation.step(TimeMs(at), &Command::Result { wish: hear, answer });
        phrase.heard = micros(began);
        let place = place_id(&heard).expect("a place wish after each phrase");
        let began = Instant::now();
        let proposal = placer.propose(&dictation);
        phrase.propose = micros(began);
        at += 50;
        let answer = WishAnswer::Placed(proposal);
        let began = Instant::now();
        let placed = dictation.step(
            TimeMs(at),
            &Command::Result {
                wish: place,
                answer,
            },
        );
        phrase.placed = micros(began);
        assert!(
            placed.failures.is_empty(),
            "placement refused at part {part}"
        );
        let began = Instant::now();
        let board = board_json_text(dictation.board(), &dictation.durable().focus);
        phrase.board = micros(began);
        assert!(!board.is_empty());
        let began = Instant::now();
        let changes = dictation.board_changes(seq);
        let focus = &dictation.durable().focus;
        let text = board_changes_json_text(&changes, dictation.board(), focus);
        phrase.changes = micros(began);
        assert!(!text.is_empty());
        seq = dictation.durable().last_seq;
        out.push(phrase);
    }
    out
}

fn wish_of(step: &Value, kind: &str) -> Option<Value> {
    let wishes = step["wishes"].as_array()?;
    wishes.iter().find(|wish| wish["kind"] == kind).cloned()
}

/// The binding's JSON path, as a web page drives it.
fn run_engine() -> (Vec<Phrase>, usize) {
    let (mut engine, _) = Engine::start(&settings(), 0).unwrap();
    let fields = description_json();
    let mut at = 0;
    let mut seq = 0;
    let mut out = Vec::with_capacity(PARTS);
    let mut board_bytes = 0;
    for part in 0..PARTS {
        let mut phrase = Phrase::default();
        let start = part as u64 * 100_000;
        let sound = pcm(part);
        for (index, chunk) in sound.chunks(FRAME).enumerate() {
            at += 100;
            let frame = SoundFrame {
                part: part as u32,
                part_start: start,
                offset: (index * FRAME) as u64,
                pcm: chunk,
            };
            let began = Instant::now();
            engine.sound(at, frame);
            phrase.sound += micros(began);
        }
        let cut = json!({ "kind": "cut", "part": part, "partStart": start,
            "length": FRAME * FRAMES })
        .to_string();
        let began = Instant::now();
        let cut = engine.step(at, &cut).unwrap();
        phrase.cut = micros(began);
        let hear = wish_of(&serde_json::from_str(&cut).unwrap(), "hear").unwrap();
        at += 300;
        let heard = json!({ "kind": "result", "wish": hear["id"],
            "answer": { "kind": "heard", "text": PHRASES[part % PHRASES.len()] } })
        .to_string();
        let began = Instant::now();
        let heard = engine.step(at, &heard).unwrap();
        phrase.heard = micros(began);
        let place = wish_of(&serde_json::from_str(&heard).unwrap(), "place").unwrap();
        let began = Instant::now();
        let answer = engine.place_by_rules(&place.to_string(), &fields).unwrap();
        phrase.propose = micros(began);
        at += 50;
        let answer: Value = serde_json::from_str(&answer).unwrap();
        let result = json!({ "kind": "result", "wish": place["id"], "answer": answer }).to_string();
        let began = Instant::now();
        let placed = engine.step(at, &result).unwrap();
        phrase.placed = micros(began);
        assert!(
            placed.contains(r#""failures":[]"#),
            "refused at part {part}"
        );
        let began = Instant::now();
        let board = engine.board();
        phrase.board = micros(began);
        board_bytes = board.len();
        let began = Instant::now();
        let changes = engine.board_changes(seq);
        phrase.changes = micros(began);
        let changes: Value = serde_json::from_str(&changes).unwrap();
        seq = changes["seq"].as_u64().unwrap();
        out.push(phrase);
    }
    (out, board_bytes)
}

fn average(phrases: &[Phrase], end: usize) -> Phrase {
    let window = &phrases[end - WINDOW..end];
    let n = window.len() as f64;
    let sum = |get: fn(&Phrase) -> f64| window.iter().map(get).sum::<f64>() / n;
    Phrase {
        sound: sum(|p| p.sound),
        cut: sum(|p| p.cut),
        heard: sum(|p| p.heard),
        propose: sum(|p| p.propose),
        placed: sum(|p| p.placed),
        board: sum(|p| p.board),
        changes: sum(|p| p.changes),
    }
}

fn show(name: &str, phrases: &[Phrase]) {
    println!("{name} (µs per phrase, average of the {WINDOW} parts before each point)");
    println!("  parts   step   sound(10)  cut   heard  placed  propose  board  changes");
    for end in AT {
        let p = average(phrases, end);
        println!(
            "  {end:>5} {:>7.0} {:>9.0} {:>5.0} {:>6.0} {:>7.0} {:>8.0} {:>6.0} {:>8.1}",
            p.step(),
            p.sound,
            p.cut,
            p.heard,
            p.placed,
            p.propose,
            p.board,
            p.changes
        );
    }
}

#[test]
#[ignore = "measurement"]
fn cost_per_phrase_at_10_100_and_300_parts() {
    let core = run_core();
    show("core", &core);
    let (engine, bytes) = run_engine();
    show("engine (JSON)", &engine);
    println!("board JSON at {PARTS} parts: {bytes} bytes");
}

#[test]
#[ignore = "measurement"]
fn where_the_board_json_goes_at_300_parts() {
    let text = settings();
    let draft = read_settings(&parse(&text, "settings").unwrap(), "settings").unwrap();
    let settings = Settings::check(&draft).unwrap();
    let placer = RulePlacer::new(Description::check(&description(), &settings).unwrap());
    let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
    let mut at = 0;
    for part in 0..PARTS {
        let start = part as u64 * 100_000;
        let sound = pcm(part);
        let mut steps = Vec::new();
        for (index, chunk) in sound.chunks(FRAME).enumerate() {
            at += 100;
            let frame = Frame {
                part: PartNo(part as u32),
                part_start: SampleOffset(start),
                offset: Samples((index * FRAME) as u64),
                pcm: chunk.to_vec(),
            };
            steps.push(dictation.step(TimeMs(at), &Command::Sound(frame)));
        }
        let cut = Command::Cut {
            part: PartNo(part as u32),
            part_start: SampleOffset(start),
            length: Samples((FRAME * FRAMES) as u64),
            voiced: true,
        };
        steps.push(dictation.step(TimeMs(at), &cut));
        let hear = hear_id(&steps.iter().collect::<Vec<_>>());
        let answer = WishAnswer::Heard {
            text: Spoken::new(PHRASES[part % PHRASES.len()].to_owned()),
            confidence: None,
            provisional: false,
        };
        let heard = dictation.step(TimeMs(at), &Command::Result { wish: hear, answer });
        let place = place_id(&heard).unwrap();
        let answer = WishAnswer::Placed(placer.propose(&dictation));
        dictation.step(
            TimeMs(at),
            &Command::Result {
                wish: place,
                answer,
            },
        );
    }
    let board = dictation.board();
    let time = |name: &str, run: &dyn Fn() -> usize| {
        let began = Instant::now();
        let mut size = 0;
        for _ in 0..20 {
            size = run();
        }
        println!("{name}: {:.0} µs ({size})", micros(began) / 20.0);
    };
    println!(
        "items {}, words {}",
        board.items.len(),
        board.reading().len()
    );
    time("reading", &|| board.reading().len());
    time("left_out_items", &|| board.left_out_items().len());
    time("reserved_words", &|| board.reserved_words().0.len());
    time("tally", &|| dictation.tally().unwrap().total() as usize);
    time("free_words", &|| shruti_place::free_words(board).len());
    time("propose", &|| placer.propose(&dictation).items.len());
    time("board_json value", &|| {
        board_json(board, &dictation.durable().focus)["items"]
            .as_array()
            .unwrap()
            .len()
    });
    time("board_json text", &|| {
        board_json(board, &dictation.durable().focus)
            .to_string()
            .len()
    });
    time("reading json by hand", &|| {
        let words = board.reading().into_iter().map(|(source, word)| {
            let text = board.sources.get(source).unwrap().words[word as usize].as_str();
            let shown = shruti_json::shapes::source_json(source);
            json!({ "source": shown, "word": word, "text": text })
        });
        Value::Array(words.collect()).to_string().len()
    });
    time("left_out json", &|| {
        board
            .left_out_items()
            .iter()
            .map(|item| shruti_json::event::item_json(item).to_string().len())
            .sum()
    });
    time("board_json_text", &|| {
        board_json_text(board, &dictation.durable().focus).len()
    });
    time("items json", &|| {
        board
            .items
            .iter()
            .map(|item| shruti_json::event::item_json(item).to_string().len())
            .sum()
    });
}
