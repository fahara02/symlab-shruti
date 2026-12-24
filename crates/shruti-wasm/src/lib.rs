//! # shruti-wasm
//!
//! The dictation of `shruti-core` for JavaScript, as WebAssembly. JSON in, JSON out: settings,
//! commands, steps, events and the board are JSON values whose shapes mirror the core's types
//! with camelCase keys and a `kind` tag for enums (see `docs/javascript.md`). Sound goes in and
//! out as `Int16Array`, never inside JSON. Every mapping is written by hand in this crate: the
//! core has no dependencies, so it derives nothing.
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
mod board;
mod command;
mod engine;
mod event;
mod reader;
mod settings;
mod shapes;
mod step;

pub use board::board_json;
pub use command::{command_json, read_command, wish_answer_json};
pub use engine::{Engine, SoundFrame, check_settings};
pub use event::event_json;
pub use reader::{JS_INTEGER_MAX, JsonProblem, parse};
pub use settings::{problems_json, read_settings, settings_json};
pub use step::step_json;
