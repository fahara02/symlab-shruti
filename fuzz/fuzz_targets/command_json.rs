//! Commands and wish answers in JSON from a client (`read_command`, `read_answer`). What reads
//! must write back to the same command, and stepping a dictation with it must not panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_core::{
    Command, Dictation, FieldDraft, LanguageDraft, RecogniserDraft, Script, Settings,
    SettingsDraft, TimeMs,
};
use shruti_json::command::read_answer;
use shruti_json::{command_json, parse, read_command, step_json, wish_answer_json};

/// A dictation that hears, places and reads live words, so every command has work to touch.
fn dictation() -> Option<Dictation> {
    let mut draft = SettingsDraft::default();
    draft.language = "en".to_owned();
    draft
        .languages
        .push(LanguageDraft::new("en", &[Script::Latin]));
    draft.recognisers.push(RecogniserDraft::new("local"));
    draft.layout.fields.push(FieldDraft::plain("notes"));
    draft.layout.fields.push(FieldDraft::plain("findings"));
    let settings = Settings::check(&draft).ok()?;
    Some(Dictation::start(settings, TimeMs(0)).0)
}

fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(value) = parse(text, "command") else {
        return;
    };
    if let Ok(answer) = read_answer(&value, "answer") {
        let written = wish_answer_json(&answer);
        assert_eq!(
            read_answer(&written, "answer").ok(),
            Some(answer),
            "answer round trip"
        );
    }
    let Ok(command) = read_command(&value, "command") else {
        return;
    };
    let written = command_json(&command);
    assert_eq!(
        read_command(&written, "command").as_ref().ok(),
        Some(&command),
        "round trip"
    );
    if let Some(mut dictation) = dictation() {
        let step = dictation.step(TimeMs(100), &command);
        let _shown = step_json(&step);
        let _step = dictation.step(TimeMs(200), &Command::Tick);
    }
});
