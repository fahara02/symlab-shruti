//! A bench manifest in TOML or JSON, checked with every clip's file read as the same bytes, so
//! the WAV reader sees them too: problems or a bench, never a panic.
//!
//! Input: one byte that chooses the format, then the manifest; the WAV bytes follow a NUL.
#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use shruti_bench::manifest::Format;
use shruti_bench::wav::{read_wav, resample};
use shruti_bench::{Bench, Manifest};

fuzz_target!(|bytes: &[u8]| {
    let Some((choice, rest)) = bytes.split_first() else {
        return;
    };
    let (text, wav) = match rest.iter().position(|byte| *byte == 0) {
        Some(at) => (&rest[..at], &rest[at.saturating_add(1)..]),
        None => (rest, &[][..]),
    };
    if let Ok(sound) = read_wav(wav) {
        let _resampled = resample(&sound, 16_000);
    }
    let Ok(text) = std::str::from_utf8(text) else {
        return;
    };
    let format = if choice & 1 == 0 {
        Format::Toml
    } else {
        Format::Json
    };
    let Ok(manifest) = Manifest::parse(text, format) else {
        return;
    };
    let read = |_path: &Path| Ok(wav.to_vec());
    let _bench = Bench::check(&manifest, &read);
});
