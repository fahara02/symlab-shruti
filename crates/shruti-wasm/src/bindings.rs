//! The WebAssembly edge: the functions and the class JavaScript sees. Text goes in and out as
//! JSON; moments and offsets arrive as `BigInt` (the package's `index.js` turns numbers into
//! them and checks them first). A problem with the host's JSON is thrown as a JavaScript `Error`
//! with a readable message; what the core answers stays data in the returned JSON.

use shruti_core::{Epoch, WishId};
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

use shruti_engine_json::{Engine, SoundFrame, check_settings};

/// The problems of settings given as JSON text, as a JSON array; `[]` when they are valid.
#[wasm_bindgen(js_name = checkSettings)]
pub fn check_settings_text(settings: &str) -> Result<String, JsError> {
    check_settings(settings).map_err(|problem| JsError::new(&problem.to_string()))
}

/// One dictation, as `index.js` wraps it.
#[wasm_bindgen]
pub struct RawDictation {
    engine: Engine,
    first_step: String,
}

#[wasm_bindgen]
impl RawDictation {
    /// Starts a dictation; its first step is taken once with `takeFirstStep`.
    pub fn start(settings: &str, at_ms: u64) -> Result<RawDictation, JsError> {
        let (engine, first_step) =
            Engine::start(settings, at_ms).map_err(|problem| JsError::new(&problem.to_string()))?;
        Ok(RawDictation { engine, first_step })
    }

    /// The JSON of the step `start` made; empty after the first call.
    #[wasm_bindgen(js_name = takeFirstStep)]
    pub fn take_first_step(&mut self) -> String {
        std::mem::take(&mut self.first_step)
    }

    /// Takes one command as JSON text; returns its step as JSON text.
    pub fn step(&mut self, at_ms: u64, command: &str) -> Result<String, JsError> {
        let step = self.engine.step(at_ms, command);
        step.map_err(|problem| JsError::new(&problem.to_string()))
    }

    /// Takes a frame of sound without JSON; returns its step as JSON text. `position` holds
    /// the part, the part's first sample on the dictation's clock and the frame's offset in the
    /// part, in that order (three numbers keep the edge within four parameters).
    pub fn sound(&mut self, at_ms: u64, position: &[u64], pcm: &[i16]) -> Result<String, JsError> {
        let (Some(part), Some(part_start), Some(offset), None) = (
            position.first().and_then(|part| u32::try_from(*part).ok()),
            position.get(1).copied(),
            position.get(2).copied(),
            position.get(3),
        ) else {
            return Err(JsError::new("sound: expected [part, partStart, offset]"));
        };
        let frame = SoundFrame {
            part,
            part_start,
            offset,
            pcm,
        };
        Ok(self.engine.sound(at_ms, frame))
    }

    /// The sound of an awaited wish, or `undefined`.
    #[wasm_bindgen(js_name = wishSound)]
    pub fn wish_sound(&self, epoch: u32, number: u64) -> Option<Vec<i16>> {
        let id = WishId {
            epoch: Epoch(epoch),
            number,
        };
        self.engine.wish_sound(id)
    }

    /// The problems an `addField` command would meet with this field, as a JSON array; `[]`
    /// when it would be added.
    /// What goes between typed words and words said after them, by the language's joining
    /// rule, as JSON text; `code` empty means the dictation's language.
    #[wasm_bindgen(js_name = afterTyped)]
    pub fn after_typed(&self, code: &str, typed: &str, said: &str) -> Result<String, JsError> {
        let decision = self.engine.after_typed(code, typed, said);
        decision.map_err(|problem| JsError::new(&problem.to_string()))
    }

    #[wasm_bindgen(js_name = checkField)]
    pub fn check_field(&self, field: &str) -> Result<String, JsError> {
        let problems = self.engine.check_field(field);
        problems.map_err(|problem| JsError::new(&problem.to_string()))
    }

    /// The board as JSON text.
    pub fn board(&self) -> String {
        self.engine.board()
    }

    /// What changed on the board after event `since_seq`, as JSON text.
    #[wasm_bindgen(js_name = boardChanges)]
    pub fn board_changes(&self, since_seq: u64) -> String {
        self.engine.board_changes(since_seq)
    }

    /// The rule placer's `placed` answer to a `place` wish, as JSON text: the wish as a step
    /// gave it and the fields' description, both as JSON text.
    #[wasm_bindgen(js_name = placeByRules)]
    pub fn place_by_rules(&self, wish: &str, description: &str) -> Result<String, JsError> {
        let answer = self.engine.place_by_rules(wish, description);
        answer.map_err(|problem| JsError::new(&problem.to_string()))
    }

    /// The check before signing as JSON text.
    pub fn readiness(&self) -> String {
        self.engine.readiness()
    }

    /// The history of the dictation as JSON text.
    pub fn history(&self) -> String {
        self.engine.history()
    }

    /// The events numbered after `after_seq` as JSON text.
    pub fn events(&self, after_seq: u64) -> String {
        self.engine.events(after_seq)
    }
}
