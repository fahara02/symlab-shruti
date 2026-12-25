//! Settings in JSON from a host or a client (`read_settings`), checked by the core: any text is
//! a typed problem or settings a dictation starts from, never a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_core::{Command, Dictation, Settings, TimeMs};
use shruti_json::{parse, problems_json, read_settings, settings_json};

fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(value) = parse(text, "settings") else {
        return;
    };
    let Ok(draft) = read_settings(&value, "settings") else {
        return;
    };
    match Settings::check(&draft) {
        Ok(settings) => {
            let _shown = settings_json(&settings);
            let (mut dictation, _step) = Dictation::start(settings, TimeMs(0));
            let _step = dictation.step(TimeMs(10), &Command::Tick);
        }
        Err(problems) => {
            let _shown = problems_json(&problems);
        }
    }
});
