//! A hub starting on a journal it did not write: records of any bytes under one dictation, as a
//! damaged or hostile journal would hold. Recovery must sort every journal into rebuilt, expired
//! or broken, and the hub must keep working, without a panic.
//!
//! Input: records, each a 2-byte little-endian length and that many bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use shruti_core::TimeMs;
use shruti_hear::FakeClock;
use shruti_server::contract::fixture::{Fixture, hub_settings};
use shruti_server::{DictationId, Journal, MemoryJournal, Record};

fuzz_target!(|bytes: &[u8]| {
    let Some(id) = DictationId::parse("fuzzed") else {
        return;
    };
    let mut journal = MemoryJournal::new();
    let mut rest = bytes;
    while let Some((length, after)) = rest.split_first_chunk::<2>() {
        let length = usize::from(u16::from_le_bytes(*length));
        let take = length.min(after.len());
        let (record, after) = after.split_at(take);
        let _decoded = Record::decode(record);
        if journal.append(&id, record).is_err() {
            return;
        }
        rest = after;
    }
    let Ok(fixture) = Fixture::on(hub_settings(), journal, FakeClock::at(TimeMs(5_000))) else {
        return;
    };
    fixture.hub.tick();
    fixture.clock.advance(shruti_core::DurationMs(120_000));
    fixture.hub.tick();
});
