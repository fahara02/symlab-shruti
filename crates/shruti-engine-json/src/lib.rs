//! # shruti-engine-json
//!
//! The dictation of `shruti-core` driven by JSON text: settings, commands, steps, events and
//! the board go in and out as JSON whose shapes mirror the core's types with camelCase keys and
//! a `kind` tag for enums (see `docs/javascript.md`). Sound goes in as 16-bit samples, never
//! inside JSON. The rule placer of `shruti-place` answers a `place` wish here too.
//!
//! This is the one engine behind both JavaScript packages: `shruti-wasm` (WebAssembly, the npm
//! package `@fhr-den/symlab-shruti`) and `shruti-node` (a native Node.js addon, the npm package
//! `@fhr-den/symlab-shruti-node`). Each binding is a thin edge over [`Engine`], so both give the
//! same JSON for the same commands, byte for byte.
//!
//! ```
//! use shruti_engine_json::Engine;
//! let settings = r#"{ "language": "en", "languages": [{ "code": "en", "scripts": ["latin"] }],
//!     "recognisers": [{ "name": "local" }], "layout": { "fields": [{ "id": "notes" }] } }"#;
//! let (mut engine, _first) = Engine::start(settings, 0).expect("valid settings");
//! let step = engine.step(100, r#"{ "kind": "tick" }"#).expect("a valid command");
//! assert!(step.contains(r#""answer":{"kind":"taken"}"#));
//! ```

mod engine;
mod placer;

pub use engine::{Engine, SoundFrame, check_settings};
pub use placer::{read_description, read_place_wish, rule_answer};
pub use shruti_json::JsonProblem;
