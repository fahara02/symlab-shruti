//! Shruti's C ABI, for Dart FFI, Swift, Kotlin and C hosts, and the same functions exported
//! from WebAssembly. A thin edge over `shruti-engine-json`, as the Node.js and WebAssembly
//! packages are, so every binding gives the same JSON for the same commands, byte for byte.
//!
//! Text goes in as UTF-8 bytes with a length. Every function that answers text returns a
//! [`ShrutiText`] the host reads with [`shruti_text_ok`], [`shruti_text_ptr`] and
//! [`shruti_text_len`], then frees with [`shruti_text_free`]; "ok" 0 means the text is the
//! problem (`path: problem`). Times are milliseconds and sequence numbers are counts, both as
//! `double`, exact up to 2^53, so a WebAssembly host passes plain numbers.
//!
//! # Safety
//!
//! Functions marked `unsafe` read or write through the pointers they are given: a dictation
//! must come from [`shruti_start`] and not be freed; a text from a function here, freed once;
//! byte and sample arrays valid for the length stated.

// DEV-006: a C ABI needs unsafe code at its edge; see docs/deviations.md.
#![allow(
    unsafe_code,
    reason = "a C ABI: every pointer is checked for null before use"
)]

use shruti_engine_json::{Engine, JsonProblem, SoundFrame, check_settings};

/// Text answered by a function: JSON, or a problem.
pub struct ShrutiText {
    ok: bool,
    bytes: Vec<u8>,
}

/// A dictation.
pub struct ShrutiDictation {
    engine: Engine,
}

fn text(result: Result<String, JsonProblem>) -> *mut ShrutiText {
    let text = match result {
        Ok(json) => ShrutiText {
            ok: true,
            bytes: json.into_bytes(),
        },
        Err(problem) => ShrutiText {
            ok: false,
            bytes: problem.to_string().into_bytes(),
        },
    };
    Box::into_raw(Box::new(text))
}

fn problem(path: &str, message: &str) -> *mut ShrutiText {
    text(Err(JsonProblem::new(path, message)))
}

/// A whole count from the host: negative and NaN give 0.
// DEV-007: counts cross the C ABI as doubles, exact below 2^53.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped first"
)]
fn whole(value: f64) -> u64 {
    if value.is_nan() || value <= 0.0 {
        0
    } else {
        value.min(9_007_199_254_740_992.0) as u64
    }
}

/// UTF-8 text from the host, or the problem.
///
/// # Safety
///
/// `bytes` holds `len` bytes, or is null with `len` 0.
unsafe fn read<'a>(bytes: *const u8, len: usize, path: &str) -> Result<&'a str, JsonProblem> {
    if bytes.is_null() {
        return if len == 0 {
            Ok("")
        } else {
            Err(JsonProblem::new(path, "no text"))
        };
    }
    // SAFETY: as documented.
    let slice = unsafe { std::slice::from_raw_parts(bytes, len) };
    std::str::from_utf8(slice).map_err(|_| JsonProblem::new(path, "not UTF-8"))
}

fn engine<'a>(pointer: *mut ShrutiDictation) -> Option<&'a mut Engine> {
    // SAFETY: the host passes a dictation from shruti_start, not freed, or null.
    unsafe { pointer.as_mut() }.map(|dictation| &mut dictation.engine)
}

/// Checks settings given as JSON; the text is their problems as a JSON array (empty when
/// valid), or the problem with the JSON itself.
///
/// # Safety
///
/// As [`read`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_check_settings(settings: *const u8, len: usize) -> *mut ShrutiText {
    // SAFETY: as documented.
    text(unsafe { read(settings, len, "settings") }.and_then(check_settings))
}

/// Starts a dictation from settings given as JSON at `at_ms`; `*first` gets its first step
/// (or the problem). Null when the settings are refused.
///
/// # Safety
///
/// As [`read`]; `first` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_start(
    settings: *const u8,
    len: usize,
    at_ms: f64,
    first: *mut *mut ShrutiText,
) -> *mut ShrutiDictation {
    // SAFETY: as documented.
    let started = unsafe { read(settings, len, "settings") }
        .and_then(|json| Engine::start(json, whole(at_ms)));
    let (pointer, answer) = match started {
        Ok((engine, step)) => (
            Box::into_raw(Box::new(ShrutiDictation { engine })),
            text(Ok(step)),
        ),
        Err(problem) => (std::ptr::null_mut(), text(Err(problem))),
    };
    if first.is_null() {
        // SAFETY: from text(), freed once.
        drop(unsafe { Box::from_raw(answer) });
    } else {
        // SAFETY: writable.
        unsafe { first.write(answer) };
    }
    pointer
}

/// Frees a dictation.
///
/// # Safety
///
/// From [`shruti_start`], freed once, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_free(pointer: *mut ShrutiDictation) {
    if !pointer.is_null() {
        // SAFETY: as documented.
        drop(unsafe { Box::from_raw(pointer) });
    }
}

/// Takes one command given as JSON; the text is its step.
///
/// # Safety
///
/// As [`read`]; `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_step(
    pointer: *mut ShrutiDictation,
    at_ms: f64,
    command: *const u8,
    len: usize,
) -> *mut ShrutiText {
    let Some(engine) = engine(pointer) else {
        return problem("dictation", "null");
    };
    // SAFETY: as documented.
    text(unsafe { read(command, len, "command") }.and_then(|json| engine.step(whole(at_ms), json)))
}

/// Takes a frame of sound (`len` samples of 16-bit PCM) without JSON; the text is its step.
///
/// # Safety
///
/// `pointer` is a live dictation; `pcm` holds `len` samples.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_sound(
    pointer: *mut ShrutiDictation,
    at_ms: f64,
    part: u32,
    part_start: f64,
    offset: f64,
    pcm: *const i16,
    len: usize,
) -> *mut ShrutiText {
    let Some(engine) = engine(pointer) else {
        return problem("dictation", "null");
    };
    if pcm.is_null() && len > 0 {
        return problem("pcm", "null");
    }
    // SAFETY: as documented.
    let samples: &[i16] = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pcm, len) }
    };
    let frame = SoundFrame {
        part,
        part_start: whole(part_start),
        offset: whole(offset),
        pcm: samples,
    };
    text(Ok(engine.sound(whole(at_ms), frame)))
}

/// The sound of an awaited `hear` or `readLive` wish (its id's `epoch` and `number`), copied
/// into `out` (room for `capacity`);
/// returns its length (call with `capacity` 0 to learn it), or −1 when there is none.
///
/// # Safety
///
/// `pointer` is a live dictation; `out` has room for `capacity` samples, or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_wish_sound(
    pointer: *mut ShrutiDictation,
    epoch: u32,
    number: f64,
    out: *mut i16,
    capacity: usize,
) -> f64 {
    let Some(engine) = engine(pointer) else {
        return -1.0;
    };
    let id = shruti_core::WishId {
        epoch: shruti_core::Epoch(epoch),
        number: whole(number),
    };
    let Some(sound) = engine.wish_sound(id) else {
        return -1.0;
    };
    if !out.is_null() {
        let count = sound.len().min(capacity);
        // SAFETY: room for `capacity`; `count` is at most that.
        unsafe { std::ptr::copy_nonoverlapping(sound.as_ptr(), out, count) };
    }
    // DEV-007: a clip length as a double for the C ABI.
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a clip length"
    )]
    let length = sound.len() as f64;
    length
}

/// The board as JSON.
///
/// # Safety
///
/// `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_board(pointer: *mut ShrutiDictation) -> *mut ShrutiText {
    engine(pointer).map_or_else(
        || problem("dictation", "null"),
        |engine| text(Ok(engine.board())),
    )
}

/// The board's changes since an event sequence number, as JSON.
///
/// # Safety
///
/// `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_board_changes(
    pointer: *mut ShrutiDictation,
    since: f64,
) -> *mut ShrutiText {
    engine(pointer).map_or_else(
        || problem("dictation", "null"),
        |engine| text(Ok(engine.board_changes(whole(since)))),
    )
}

/// The events after a sequence number, as JSON.
///
/// # Safety
///
/// `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_events(
    pointer: *mut ShrutiDictation,
    after: f64,
) -> *mut ShrutiText {
    engine(pointer).map_or_else(
        || problem("dictation", "null"),
        |engine| text(Ok(engine.events(whole(after)))),
    )
}

/// Whether the dictation may be signed off, as JSON.
///
/// # Safety
///
/// `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_readiness(pointer: *mut ShrutiDictation) -> *mut ShrutiText {
    engine(pointer).map_or_else(
        || problem("dictation", "null"),
        |engine| text(Ok(engine.readiness())),
    )
}

/// The dictation's history, as JSON.
///
/// # Safety
///
/// `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_history(pointer: *mut ShrutiDictation) -> *mut ShrutiText {
    engine(pointer).map_or_else(
        || problem("dictation", "null"),
        |engine| text(Ok(engine.history())),
    )
}

/// The problems an `addField` command would meet with this field (JSON), as a JSON array.
///
/// # Safety
///
/// As [`read`]; `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_check_field(
    pointer: *mut ShrutiDictation,
    field: *const u8,
    len: usize,
) -> *mut ShrutiText {
    let Some(engine) = engine(pointer) else {
        return problem("dictation", "null");
    };
    // SAFETY: as documented.
    text(unsafe { read(field, len, "field") }.and_then(|json| engine.check_field(json)))
}

/// Answers a `place` wish (JSON) by the rule placer, for a description (JSON).
///
/// # Safety
///
/// As [`read`] for both texts; `pointer` is a live dictation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_place_by_rules(
    pointer: *mut ShrutiDictation,
    wish: *const u8,
    wish_len: usize,
    description: *const u8,
    description_len: usize,
) -> *mut ShrutiText {
    let Some(engine) = engine(pointer) else {
        return problem("dictation", "null");
    };
    // SAFETY: as documented.
    let texts = unsafe {
        read(wish, wish_len, "wish")
            .and_then(|w| Ok((w, read(description, description_len, "description")?)))
    };
    text(texts.and_then(|(wish, description)| engine.place_by_rules(wish, description)))
}

/// 1 when the text is JSON, 0 when it is a problem.
///
/// # Safety
///
/// A text from a function here, not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_text_ok(text: *const ShrutiText) -> u32 {
    // SAFETY: as documented.
    unsafe { text.as_ref() }.map_or(0, |text| u32::from(text.ok))
}

/// The text's UTF-8 bytes.
///
/// # Safety
///
/// A text from a function here, not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_text_ptr(text: *const ShrutiText) -> *const u8 {
    // SAFETY: as documented.
    unsafe { text.as_ref() }.map_or(std::ptr::null(), |text| text.bytes.as_ptr())
}

/// The text's length in bytes.
///
/// # Safety
///
/// A text from a function here, not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_text_len(text: *const ShrutiText) -> usize {
    // SAFETY: as documented.
    unsafe { text.as_ref() }.map_or(0, |text| text.bytes.len())
}

/// Frees a text.
///
/// # Safety
///
/// A text from a function here, freed once, or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_text_free(text: *mut ShrutiText) {
    if !text.is_null() {
        // SAFETY: as documented.
        drop(unsafe { Box::from_raw(text) });
    }
}

/// Memory for `len` bytes, for hosts (WebAssembly) that pass arrays through the module's
/// memory; free it with [`shruti_dealloc`] and the same `len`.
#[unsafe(no_mangle)]
pub extern "C" fn shruti_alloc(len: usize) -> *mut u8 {
    let mut buffer = vec![0_u8; len].into_boxed_slice();
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer
}

/// Frees memory from [`shruti_alloc`].
///
/// # Safety
///
/// From [`shruti_alloc`] with this length, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shruti_dealloc(pointer: *mut u8, len: usize) {
    if !pointer.is_null() {
        // SAFETY: as documented.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, len)) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(text: *mut ShrutiText) -> (bool, String) {
        unsafe {
            let ok = shruti_text_ok(text) == 1;
            let bytes = std::slice::from_raw_parts(shruti_text_ptr(text), shruti_text_len(text));
            let value = String::from_utf8(bytes.to_vec()).unwrap();
            shruti_text_free(text);
            (ok, value)
        }
    }

    const SETTINGS: &str = r#"{ "language": "en",
        "languages": [{ "code": "en", "scripts": ["latin"] }],
        "recognisers": [{ "name": "local" }],
        "layout": { "fields": [{ "id": "notes" }] }, "liveWords": false }"#;

    #[test]
    fn a_dictation_through_the_c_functions_hears_a_cut_part() {
        let mut first = std::ptr::null_mut();
        let dictation = unsafe { shruti_start(SETTINGS.as_ptr(), SETTINGS.len(), 0.0, &mut first) };
        assert!(!dictation.is_null());
        assert!(read_text(first).0);
        let pcm = vec![500_i16; 16_000];
        let (ok, step) = read_text(unsafe {
            shruti_sound(dictation, 10.0, 0, 0.0, 0.0, pcm.as_ptr(), pcm.len())
        });
        assert!(
            ok && step.contains(r#""answer":{"kind":"taken"}"#),
            "{step}"
        );
        let cut =
            r#"{ "kind": "cut", "part": 0, "partStart": 0, "length": 16000, "voiced": true }"#;
        let (ok, step) =
            read_text(unsafe { shruti_step(dictation, 20.0, cut.as_ptr(), cut.len()) });
        assert!(ok && step.contains("hear"), "{step}");
        let bad = r#"{ "kind": "nonsense" }"#;
        let (ok, problem) =
            read_text(unsafe { shruti_step(dictation, 30.0, bad.as_ptr(), bad.len()) });
        assert!(!ok && problem.starts_with("command"), "{problem}");
        unsafe { shruti_free(dictation) };
    }

    #[test]
    fn refused_settings_give_no_dictation_and_say_why() {
        let bad = r#"{ "language": "xx" }"#;
        let mut first = std::ptr::null_mut();
        let dictation = unsafe { shruti_start(bad.as_ptr(), bad.len(), 0.0, &mut first) };
        assert!(dictation.is_null());
        let (ok, problem) = read_text(first);
        assert!(!ok && problem.starts_with("settings"), "{problem}");
    }
}
