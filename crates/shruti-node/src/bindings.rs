//! The Node-API edge: the function and the class JavaScript sees. Text goes in and out as JSON;
//! moments and offsets arrive as `BigInt`, as in the WebAssembly package, so both raw bindings
//! have one shape and `npm/shruti/dictation.js` drives either (it checks the numbers first;
//! they are checked again here). A problem with the host's JSON is thrown as a JavaScript
//! `Error` with the same message as the WebAssembly package; what the core answers stays data
//! in the returned JSON.
//!
//! Each method is one line over [`Engine`]: a method added to the engine is added here with its
//! own line, and to the method table of `npm/shruti/dictation.js`.

use napi::bindgen_prelude::{BigInt, Int16Array, Result};
use napi_derive::napi;
use shruti_core::{Epoch, WishId};
use shruti_engine_json::{Engine, JsonProblem, SoundFrame, check_settings};

/// A problem with the host's input as a thrown `Error` whose message is the problem's text.
fn thrown(problem: &JsonProblem) -> napi::Error {
    napi::Error::from_reason(problem.to_string())
}

/// A `BigInt` from JavaScript as `u64`, or a thrown `Error` naming `what`.
fn whole(value: &BigInt, what: &str) -> Result<u64> {
    match value.get_u64() {
        (false, number, true) => Ok(number),
        (_, _, _) => {
            let problem = format!("{what}: expected a whole number from 0 to 2^64 - 1");
            Err(napi::Error::from_reason(problem))
        }
    }
}

/// The problems of settings given as JSON text, as a JSON array; `[]` when they are valid.
#[napi(js_name = "checkSettings")]
pub fn check_settings_text(settings: String) -> Result<String> {
    check_settings(&settings).map_err(|problem| thrown(&problem))
}

/// One dictation, as `index.js` wraps it.
#[napi]
pub struct RawDictation {
    /// The engine; `None` once freed.
    engine: Option<Engine>,
    first_step: String,
}

/// The error of a call on a freed dictation.
fn freed() -> napi::Error {
    napi::Error::from_reason("this dictation was freed")
}

#[napi]
impl RawDictation {
    /// Starts a dictation; its first step is taken once with `takeFirstStep`.
    #[napi(factory)]
    pub fn start(settings: String, at_ms: BigInt) -> Result<RawDictation> {
        let at_ms = whole(&at_ms, "nowMs")?;
        let (engine, first_step) =
            Engine::start(&settings, at_ms).map_err(|problem| thrown(&problem))?;
        let engine = Some(engine);
        Ok(RawDictation { engine, first_step })
    }

    /// Gives the engine's memory back now rather than when the object is collected.
    #[napi]
    pub fn free(&mut self) {
        self.engine = None;
    }

    /// The JSON of the step `start` made; empty after the first call.
    #[napi]
    pub fn take_first_step(&mut self) -> String {
        std::mem::take(&mut self.first_step)
    }

    /// Takes one command as JSON text; returns its step as JSON text.
    #[napi]
    pub fn step(&mut self, at_ms: BigInt, command: String) -> Result<String> {
        let at_ms = whole(&at_ms, "nowMs")?;
        let step = self.engine_mut()?.step(at_ms, &command);
        step.map_err(|problem| thrown(&problem))
    }

    /// Takes a frame of sound without JSON; returns its step as JSON text. `position` holds
    /// the part, the part's first sample on the dictation's clock and the frame's offset in the
    /// part, in that order, as in the WebAssembly package. The samples are read where
    /// JavaScript keeps them; the engine copies them once, into the core's frame.
    #[napi]
    pub fn sound(&mut self, at_ms: BigInt, position: &[u64], pcm: &[i16]) -> Result<String> {
        let (Some(part), Some(part_start), Some(offset), None) = (
            position.first().and_then(|part| u32::try_from(*part).ok()),
            position.get(1).copied(),
            position.get(2).copied(),
            position.get(3),
        ) else {
            let problem = "sound: expected [part, partStart, offset]";
            return Err(napi::Error::from_reason(problem));
        };
        let frame = SoundFrame {
            part,
            part_start,
            offset,
            pcm,
        };
        Ok(self.engine_mut()?.sound(whole(&at_ms, "nowMs")?, frame))
    }

    /// The sound of an awaited wish, or `null` (`index.js` gives `undefined`).
    #[napi]
    pub fn wish_sound(&self, epoch: u32, number: BigInt) -> Result<Option<Int16Array>> {
        let id = WishId {
            epoch: Epoch(epoch),
            number: whole(&number, "wishSound: number")?,
        };
        Ok(self.engine()?.wish_sound(id).map(Int16Array::new))
    }

    /// The board as JSON text.
    #[napi]
    pub fn board(&self) -> Result<String> {
        Ok(self.engine()?.board())
    }

    /// What changed on the board after event `since_seq`, as JSON text.
    #[napi(js_name = "boardChanges")]
    pub fn board_changes(&self, since_seq: BigInt) -> Result<String> {
        Ok(self.engine()?.board_changes(whole(&since_seq, "sinceSeq")?))
    }

    /// The rule placer's `placed` answer to a `place` wish, as JSON text: the wish as a step
    /// gave it and the fields' description, both as JSON text.
    #[napi]
    pub fn place_by_rules(&self, wish: String, description: String) -> Result<String> {
        let answer = self.engine()?.place_by_rules(&wish, &description);
        answer.map_err(|problem| thrown(&problem))
    }

    /// What goes between typed words and words said after them, by the language's joining
    /// rule, as JSON text; `code` empty means the dictation's language.
    #[napi]
    pub fn after_typed(&self, code: String, typed: String, said: String) -> Result<String> {
        let decision = self.engine()?.after_typed(&code, &typed, &said);
        decision.map_err(|problem| thrown(&problem))
    }

    /// The problems an `addField` command would meet with this field, as a JSON array; `[]`
    /// when it would be added.
    #[napi]
    pub fn check_field(&self, field: String) -> Result<String> {
        let problems = self.engine()?.check_field(&field);
        problems.map_err(|problem| thrown(&problem))
    }

    /// The check before signing as JSON text.
    #[napi]
    pub fn readiness(&self) -> Result<String> {
        Ok(self.engine()?.readiness())
    }

    /// The history of the dictation as JSON text.
    #[napi]
    pub fn history(&self) -> Result<String> {
        Ok(self.engine()?.history())
    }

    /// The events numbered after `after_seq` as JSON text.
    #[napi]
    pub fn events(&self, after_seq: BigInt) -> Result<String> {
        Ok(self.engine()?.events(whole(&after_seq, "afterSeq")?))
    }
}

impl RawDictation {
    /// The engine, or a thrown `Error` once freed.
    fn engine(&self) -> Result<&Engine> {
        self.engine.as_ref().ok_or_else(freed)
    }

    /// The engine to change, or a thrown `Error` once freed.
    fn engine_mut(&mut self) -> Result<&mut Engine> {
        self.engine.as_mut().ok_or_else(freed)
    }
}
