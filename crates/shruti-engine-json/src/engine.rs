//! A dictation driven by JSON text: what the JavaScript class does, without JavaScript, so it is
//! tested natively. It also keeps the sound of the wishes still awaited, because a step's JSON
//! carries none: the host fetches it by the wish's id.

use std::collections::BTreeMap;

use shruti_core::{
    Answer, Clip, Command, Dictation, Frame, PartNo, SampleOffset, Samples, Seq, Settings, Step,
    TimeMs, Wish, WishId,
};

use shruti_json::{
    JsonProblem, board_changes_json_text, board_json_text, event_json, parse, problems_json,
    read_command, read_field, read_settings, step_json,
};

/// The problems of a settings draft given as JSON text, as a JSON array; empty when valid.
pub fn check_settings(settings: &str) -> Result<String, JsonProblem> {
    let draft = read_settings(&parse(settings, "settings")?, "settings")?;
    let problems = match Settings::check(&draft) {
        Ok(_) => Vec::new(),
        Err(problems) => problems,
    };
    Ok(problems_json(&problems).to_string())
}

/// A frame of sound as the fast path receives it, without JSON.
#[derive(Clone, Copy, Debug)]
pub struct SoundFrame<'pcm> {
    /// The part.
    pub part: u32,
    /// The part's first sample on the dictation's clock.
    pub part_start: u64,
    /// The offset of the first sample in the part.
    pub offset: u64,
    /// The samples.
    pub pcm: &'pcm [i16],
}

/// A dictation with the sound of its awaited wishes.
#[derive(Debug)]
pub struct Engine {
    dictation: Dictation,
    sounds: BTreeMap<WishId, Clip>,
}

impl Engine {
    /// Starts a dictation from settings given as JSON text. Returns it with its first step's
    /// JSON; settings with problems are refused with every problem's message.
    pub fn start(settings: &str, at_ms: u64) -> Result<(Engine, String), JsonProblem> {
        let draft = read_settings(&parse(settings, "settings")?, "settings")?;
        let checked = Settings::check(&draft).map_err(|problems| {
            let value = problems_json(&problems);
            let messages = value.as_array().into_iter().flatten();
            let messages: Vec<&str> = messages
                .filter_map(|problem| problem.get("message")?.as_str())
                .collect();
            let problem = format!("not valid: {}", messages.join("; "));
            JsonProblem::new("settings", &problem)
        })?;
        let (dictation, step) = Dictation::start(checked, TimeMs(at_ms));
        let mut engine = Engine {
            dictation,
            sounds: BTreeMap::new(),
        };
        let first = engine.keep_sounds(None, &step);
        Ok((engine, first))
    }

    /// Takes one command given as JSON text and returns its step's JSON.
    pub fn step(&mut self, at_ms: u64, command: &str) -> Result<String, JsonProblem> {
        let command = read_command(&parse(command, "command")?, "command")?;
        Ok(self.run(at_ms, &command))
    }

    /// Takes a frame of sound without JSON and returns its step's JSON.
    pub fn sound(&mut self, at_ms: u64, frame: SoundFrame<'_>) -> String {
        let command = Command::Sound(Frame {
            part: PartNo(frame.part),
            part_start: SampleOffset(frame.part_start),
            offset: Samples(frame.offset),
            pcm: frame.pcm.to_vec(),
        });
        self.run(at_ms, &command)
    }

    /// The sound of an awaited `hear` or `readLive` wish; `None` once it is answered or
    /// forgotten, or for any other id.
    #[must_use]
    pub fn wish_sound(&self, id: WishId) -> Option<Vec<i16>> {
        self.sounds.get(&id).map(|clip| clip.samples().to_vec())
    }

    /// The problems an `addField` command would meet with this field, given as JSON text, as a
    /// JSON array; empty when the field would be added. Nothing changes.
    pub fn check_field(&self, field: &str) -> Result<String, JsonProblem> {
        let field = read_field(&parse(field, "field")?, "field")?;
        Ok(problems_json(&self.dictation.check_field(&field)).to_string())
    }

    /// What goes between words a person typed and words said after them, by the joining rule
    /// of the language `code` (the dictation's language when `code` is empty), as JSON text:
    /// `{ "join": "one" | "two" | "unsure", "reason": "...", "between": " " | ". " | null }`.
    /// `between: null` means: keep the said words in an item of their own (shown to confirm
    /// when the join is unsure). Nothing changes.
    pub fn after_typed(&self, code: &str, typed: &str, said: &str) -> Result<String, JsonProblem> {
        let settings = self.dictation.settings();
        let wanted = if code.is_empty() {
            settings.starting_language()
        } else {
            code
        };
        let Some(language) = settings.language(wanted) else {
            return Err(JsonProblem::new(
                "language",
                "not a language of these settings",
            ));
        };
        let after = language.after_typed(typed, said);
        Ok(joining_json(&after).to_string())
    }

    /// The board's JSON: items, questions, the reading and the focus.
    #[must_use]
    pub fn board(&self) -> String {
        let focus = &self.dictation.durable().focus;
        board_json_text(self.dictation.board(), focus)
    }

    /// What changed on the board after event `since_seq`, as JSON (`board_changes_json`):
    /// only the items and phrases that changed, so that a page that keeps the board pays for
    /// the change, not for the whole dictation. An event not reached yet answers `readWhole`.
    #[must_use]
    pub fn board_changes(&self, since_seq: u64) -> String {
        let focus = &self.dictation.durable().focus;
        let changes = self.dictation.board_changes(Seq(since_seq));
        board_changes_json_text(&changes, self.dictation.board(), focus)
    }

    /// The answer of the rule placer of `shruti-place` to a `place` wish, as JSON text: the
    /// words of this dictation's board placed by the fields' description (see `placer`).
    pub fn place_by_rules(&self, wish: &str, description: &str) -> Result<String, JsonProblem> {
        crate::placer::rule_answer(&self.dictation, wish, description)
    }

    /// The check before signing as JSON: what still stands between the dictation and its
    /// signature.
    #[must_use]
    pub fn readiness(&self) -> String {
        shruti_json::readiness_json(&self.dictation.readiness()).to_string()
    }

    /// The history of the dictation, read from its events, as a JSON array.
    #[must_use]
    pub fn history(&self) -> String {
        let entries = shruti_core::history(self.dictation.events());
        shruti_json::history_json(&entries).to_string()
    }

    /// The JSON array of the events numbered after `after_seq`; 0 gives them all.
    #[must_use]
    pub fn events(&self, after_seq: u64) -> String {
        let events = self.dictation.events_after(Seq(after_seq)).iter();
        serde_json::Value::Array(events.map(event_json).collect()).to_string()
    }

    /// The number of wishes whose sound is kept.
    #[must_use]
    pub fn kept_sounds(&self) -> usize {
        self.sounds.len()
    }

    /// Runs one command and returns its step's JSON.
    fn run(&mut self, at_ms: u64, command: &Command) -> String {
        let step = self.dictation.step(TimeMs(at_ms), command);
        let answered = match command {
            Command::Result { wish, .. } => Some(*wish),
            Command::Sound(_)
            | Command::Cut { .. }
            | Command::Discard { .. }
            | Command::Pause
            | Command::Unpause
            | Command::Language { .. }
            | Command::Focus(_)
            | Command::Undo { .. }
            | Command::Answer { .. }
            | Command::Edited { .. }
            | Command::LateText { .. }
            | Command::Stop { .. }
            | Command::Tick
            | Command::PlaceAgain
            | Command::AddField { .. }
            | Command::Reserve { .. } => None,
        };
        self.keep_sounds(answered, &step)
    }

    /// Keeps the sound of new wishes and drops it for wishes answered, forgotten or ended with
    /// the dictation, so that it never outgrows the wishes awaited. Returns the step's JSON.
    fn keep_sounds(&mut self, answered: Option<WishId>, step: &Step) -> String {
        if let Some(wish) = answered {
            if matches!(step.answer, Answer::Taken | Answer::AlreadyHad) {
                let _answered = self.sounds.remove(&wish);
            }
        }
        for wish in &step.wishes {
            match wish {
                Wish::Hear(hear) => {
                    let _earlier = self.sounds.insert(hear.id, hear.sound.clone());
                }
                Wish::ReadLive(live) => {
                    let _earlier = self.sounds.insert(live.id, live.sound.clone());
                }
                Wish::Forget(id) => {
                    let _forgotten = self.sounds.remove(id);
                }
                Wish::Place(_) => {}
            }
        }
        if self.dictation.is_finished() {
            self.sounds.clear();
        }
        step_json(step).to_string()
    }
}

/// The JSON of a joining decision after typed words.
fn joining_json(after: &shruti_core::AfterTyped) -> serde_json::Value {
    let join = match after.joint.join {
        shruti_core::Join::One => "one",
        shruti_core::Join::Two => "two",
        shruti_core::Join::Unsure => "unsure",
    };
    let reason = lower_first(&format!("{:?}", after.joint.reason));
    serde_json::json!({ "join": join, "reason": reason, "between": after.between })
}

/// The text with its first letter in lower case: `LeftCannotEnd` becomes `leftCannotEnd`.
fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const SETTINGS: &str = r#"{ "language": "en", "liveWords": false,
        "languages": [{ "code": "en", "scripts": ["latin"] }],
        "recognisers": [{ "name": "local" }], "layout": { "fields": [{ "id": "notes" }] } }"#;

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn wish(step: &Value, kind: &str) -> Value {
        let wishes = step["wishes"].as_array().unwrap();
        wishes
            .iter()
            .find(|wish| wish["kind"] == kind)
            .unwrap()
            .clone()
    }

    /// Runs a whole dictation and returns every JSON text it gave.
    fn run() -> Vec<String> {
        let (mut engine, first) = Engine::start(SETTINGS, 0).unwrap();
        let pcm: Vec<i16> = (1..=16_000).map(|sample| (sample % 300) | 1).collect();
        let frame = SoundFrame {
            part: 0,
            part_start: 0,
            offset: 0,
            pcm: &pcm,
        };
        let sound = engine.sound(1_000, frame);
        let cut = json!({ "kind": "cut", "part": 0, "partStart": 0, "length": 16_000 });
        let cut = engine.step(1_000, &cut.to_string()).unwrap();
        let hear = wish(&parsed(&cut), "hear");
        let id = read_wish_id(&hear["id"]);
        assert_eq!(engine.wish_sound(id), Some(pcm.clone()));
        let answer = json!({ "kind": "result", "wish": hear["id"],
            "answer": { "kind": "heard", "text": "no water seen" } });
        let heard = engine.step(1_300, &answer.to_string()).unwrap();
        assert_eq!(engine.wish_sound(id), None);
        assert_eq!(engine.kept_sounds(), 0);
        let place = wish(&parsed(&heard), "place");
        let board = parsed(&engine.board());
        let answer = json!({ "kind": "result", "wish": place["id"], "answer": { "kind": "placed",
            "items": [{ "place": { "kind": "field", "field": "notes" },
                "spans": [{ "source": board["reading"][0]["source"],
                    "words": { "start": 0, "end": 3 } }] }] } });
        let placed = engine.step(1_600, &answer.to_string()).unwrap();
        let stopped = engine
            .step(1_700, r#"{ "kind": "stop", "nextPart": 1 }"#)
            .unwrap();
        vec![
            first,
            sound,
            cut,
            heard,
            placed,
            stopped,
            engine.board(),
            engine.events(0),
        ]
    }

    fn read_wish_id(value: &Value) -> WishId {
        shruti_json::shapes::read_wish_id(value, "id").unwrap()
    }

    #[test]
    fn a_whole_dictation_runs_on_json() {
        let outputs = run();
        let stopped = parsed(&outputs[5]);
        let kinds: Vec<&str> = stopped["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.contains(&"finished"), "{kinds:?}");
        let board = parsed(&outputs[6]);
        assert_eq!(board["items"][0]["text"], "no water seen");
        assert_eq!(board["items"][0]["place"]["field"], "notes");
        let events = parsed(&outputs[7]);
        assert_eq!(events[0]["kind"], "started");
        assert_eq!(events[0]["seq"], 1);
    }

    #[test]
    fn the_same_commands_give_the_same_json() {
        assert_eq!(run(), run());
    }

    // covers: REQ-JOIN-009
    #[test]
    fn after_typed_answers_by_the_joining_rule() {
        let (engine, _) = Engine::start(SETTINGS, 0).unwrap();
        let one = parsed(
            &engine
                .after_typed("", "There is no", "broken glass.")
                .unwrap(),
        );
        assert_eq!(one["join"], "one");
        assert_eq!(one["between"], " ");
        let two = parsed(
            &engine
                .after_typed("", "No broken glass", "Small crack here.")
                .unwrap(),
        );
        assert_eq!(two["join"], "two");
        assert!(engine.after_typed("xx", "a", "b").is_err());
    }

    // covers: REQ-AGAIN-001
    #[test]
    fn place_again_runs_on_json() {
        let (mut engine, _) = Engine::start(SETTINGS, 0).unwrap();
        let again = parsed(&engine.step(10, r#"{ "kind": "placeAgain" }"#).unwrap());
        assert_eq!(again["answer"]["kind"], "taken");
        assert_eq!(again["events"][0]["kind"], "placeAsked");
        assert_eq!(wish(&again, "place")["kind"], "place");
        let history = parsed(&engine.history());
        assert_eq!(history[1]["kind"], "placeAsked");
    }

    // covers: REQ-LAYOUT-001
    #[test]
    fn add_field_runs_on_json() {
        let (mut engine, _) = Engine::start(SETTINGS, 0).unwrap();
        assert_eq!(
            engine.check_field(r#"{ "id": "extra" }"#),
            Ok("[]".to_owned())
        );
        let field =
            r#"{ "kind": "addField", "field": { "id": "extra", "fields": [{ "id": "a" }] } }"#;
        let added = parsed(&engine.step(20, field).unwrap());
        assert_eq!(added["answer"]["kind"], "taken");
        assert_eq!(added["events"][0]["kind"], "fieldAdded");
        assert_eq!(added["events"][0]["field"]["fields"][0]["id"], "a");
        assert_eq!(parsed(&engine.history())[1]["kind"], "fieldAdded");
    }

    // covers: REQ-LAYOUT-001
    #[test]
    fn a_field_the_check_refuses_lists_its_problems_on_json() {
        let (mut engine, _) = Engine::start(SETTINGS, 0).unwrap();
        let problems = parsed(&engine.check_field(r#"{ "id": "notes" }"#).unwrap());
        assert_eq!(problems[0]["kind"], "duplicate");
        let notes = r#"{ "kind": "addField", "field": { "id": "notes" } }"#;
        let refused = parsed(&engine.step(30, notes).unwrap());
        assert_eq!(refused["answer"]["why"]["kind"], "badField");
        let problem = engine.check_field(r#"{ "idd": "x" }"#).unwrap_err();
        assert_eq!(problem.path, "field");
    }

    #[test]
    fn bad_input_is_a_problem_and_the_cores_answers_stay_data() {
        let problem = Engine::start("{", 0).unwrap_err();
        assert!(problem.problem.starts_with("not valid JSON"), "{problem}");
        let problem = Engine::start(r#"{ "language": "en" }"#, 0).unwrap_err();
        assert!(
            problem.problem.contains("missing: a recogniser"),
            "{problem}"
        );
        let (mut engine, _) = Engine::start(SETTINGS, 0).unwrap();
        let problem = engine.step(0, r#"{ "kind": "cut" }"#).unwrap_err();
        assert_eq!(problem.path, "command.part");
        let refused = parsed(&engine.step(0, r#"{ "kind": "undo" }"#).unwrap());
        assert_eq!(refused["answer"]["kind"], "refused");
        assert_eq!(refused["answer"]["why"]["kind"], "nothingToUndo");
        assert_eq!(check_settings(SETTINGS), Ok("[]".to_owned()));
    }
}
