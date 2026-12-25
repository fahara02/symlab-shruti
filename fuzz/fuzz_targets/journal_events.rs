//! A journal's bytes, as a host keeps them (`Dictation::encoded`), read back with
//! `decode_events`. Bytes that read at all must be the one canonical form of what they read as,
//! and the events must replay, give a history and rebuild a dictation without a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_core::{Command, Dictation, Durable, Encoder, TimeMs, decode_events, history};

fuzz_target!(|bytes: &[u8]| {
    let Ok(events) = decode_events(bytes) else {
        return;
    };
    let mut again = Encoder::new();
    again.list(&events);
    assert_eq!(again.bytes(), bytes, "read bytes are canonical");
    let _replayed = Durable::replay(&events);
    let _entries = history(&events);
    if let Ok((mut dictation, _step)) = Dictation::rebuild(events, TimeMs(1_000)) {
        let _step = dictation.step(TimeMs(2_000), &Command::Tick);
        let next_part = dictation.next_commit();
        let _step = dictation.step(TimeMs(600_000), &Command::Stop { next_part });
        let _step = dictation.step(TimeMs(1_200_000), &Command::Tick);
        let _encoded = dictation.encoded();
    }
});
