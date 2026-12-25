//! # shruti-wasm
//!
//! The dictation of `shruti-core` for JavaScript, as WebAssembly. JSON in, JSON out: settings,
//! commands, steps, events and the board are JSON values whose shapes mirror the core's types
//! with camelCase keys and a `kind` tag for enums (see `docs/javascript.md`). Sound goes in and
//! out as `Int16Array`, never inside JSON. The mappings are written by hand in `shruti-json`,
//! which the server's JSON transports share, and re-exported here.
//!
//! The engine itself lives in `shruti-engine-json`, shared with the native Node.js addon
//! (`shruti-node`), so both give the same JSON; this crate is the WebAssembly edge over it.
//!
//! The rule placer of `shruti-place` answers a `place` wish here too (`Engine::place_by_rules`,
//! `placeByRules` in JavaScript), with the same result as the crate.
//!
//! This file is the table of contents. The npm package `@fhr-den/symlab-shruti` wraps the
//! exports of `bindings` in a small JavaScript class.
//!
//! ```
//! use shruti_wasm::Engine;
//! let settings = r#"{ "language": "en", "languages": [{ "code": "en", "scripts": ["latin"] }],
//!     "recognisers": [{ "name": "local" }], "layout": { "fields": [{ "id": "notes" }] } }"#;
//! let (mut engine, _first) = Engine::start(settings, 0).expect("valid settings");
//! let step = engine.step(100, r#"{ "kind": "tick" }"#).expect("a valid command");
//! assert!(step.contains(r#""answer":{"kind":"taken"}"#));
//! ```

mod bindings;

pub use shruti_engine_json::{
    Engine, SoundFrame, check_settings, read_description, read_place_wish, rule_answer,
};
pub use shruti_json::{
    JS_INTEGER_MAX, JsonProblem, board_json, command_json, event_json, parse, problems_json,
    read_command, read_settings, settings_json, step_json, wish_answer_json,
};
