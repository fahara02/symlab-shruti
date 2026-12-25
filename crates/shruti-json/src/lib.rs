//! # shruti-json
//!
//! The JSON forms of `shruti-core`'s values: settings, commands, steps, events, the board, and
//! the answers to wishes. Shapes mirror the core's types with camelCase keys and a `kind` tag for
//! enums (see `docs/javascript.md`). Every mapping is written by hand: the core has no
//! dependencies, so it derives nothing. Reading checks every value where it is read and names the
//! path of a wrong one ([`JsonProblem`]); objects refuse keys they do not know.
//!
//! Two users share these forms, so they cannot drift apart: the WebAssembly package
//! (`shruti-wasm`) and the JSON transports of the server (`shruti-serve`).
//!
//! ```
//! use shruti_json::{parse, read_command, command_json};
//! let value = parse(r#"{ "kind": "cut", "part": 0, "partStart": 0, "length": 16000 }"#, "command")
//!     .expect("valid JSON");
//! let command = read_command(&value, "command").expect("a cut");
//! assert_eq!(command_json(&command), value);
//! ```
//!
//! This file is the table of contents of the public API.

#![forbid(unsafe_code)]

pub mod board;
pub mod command;
pub mod event;
pub mod reader;
pub mod settings;
pub mod shapes;
pub mod signing;
pub mod step;

pub use board::{board_changes_json, board_changes_json_text, board_json, board_json_text};
pub use command::{command_json, read_command, wish_answer_json};
pub use event::event_json;
pub use reader::{JS_INTEGER_MAX, JsonProblem, parse};
pub use settings::{field_json, problems_json, read_field, read_settings, settings_json};
pub use signing::{history_json, readiness_json};
pub use step::{answer_json, failure_json, live_words_json, note_json, step_json};
