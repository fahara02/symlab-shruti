//! Real models in the real worker. Ignored by default: they need models fetched by
//! `crates/shruti-native/scripts/fetch-models.sh` into `$SHRUTI_MODELS`, and the worker built with
//! the engine's feature. Run on the build machine:
//!
//! ```sh
//! SHRUTI_MODELS=/w/target/models cargo test -p shruti-native --features sherpa \
//!     --test models -- --ignored --nocapture --test-threads 1
//! ```
//!
//! They measure the worker's start, the decode time per second of sound, and the time to the
//! next ready worker after a crash, and print them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::print_stderr,
    dead_code,
    missing_docs,
    unused_results
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::contract::{ContractInput, check};
use shruti_hear::{Recognise, Request, SystemClock};
use shruti_native::{NativeRecogniser, Supervision, WorkerCommand};

const WORKER: &str = env!("CARGO_BIN_EXE_shruti-native-worker");
const THREADS: &str = "4";

fn models() -> PathBuf {
    PathBuf::from(std::env::var("SHRUTI_MODELS").expect("SHRUTI_MODELS names the model folder"))
}

fn moonshine_dir() -> PathBuf {
    models().join("sherpa-onnx-moonshine-tiny-en-int8")
}

/// A mono PCM16 WAV file: its samples and rate.
fn wav(path: &Path) -> (Vec<i16>, u32) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[0..4], b"RIFF");
    let (mut at, mut rate, mut samples) = (12, 0, Vec::new());
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if id == b"fmt " {
            assert_eq!(u16::from_le_bytes([body[0], body[1]]), 1, "PCM");
            assert_eq!(u16::from_le_bytes([body[2], body[3]]), 1, "mono");
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            assert_eq!(u16::from_le_bytes([body[14], body[15]]), 16, "16 bits");
        }
        if id == b"data" {
            samples = body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    (samples, rate)
}

/// The words said in a test wav, from the model's own `trans.txt`, when it has one.
fn said(dir: &Path, wav_name: &str) -> Option<String> {
    let listing = std::fs::read_to_string(dir.join("test_wavs").join("trans.txt")).ok()?;
    let stem = wav_name.trim_end_matches(".wav");
    listing.lines().find_map(|line| {
        let (name, words) = line.split_once(char::is_whitespace)?;
        (name.trim_end_matches(".wav") == stem).then(|| words.trim().to_owned())
    })
}

fn start(arguments: &[&str]) -> (NativeRecogniser, Duration) {
    start_with(arguments, Vec::new())
}

fn start_with(
    arguments: &[&str],
    environment: Vec<(OsString, OsString)>,
) -> (NativeRecogniser, Duration) {
    let supervision = Supervision {
        start_budget: Duration::from_secs(120),
        ..Supervision::default()
    };
    let mut command = WorkerCommand::new(WORKER, arguments);
    command.show_errors = true;
    command.environment = environment;
    let mut recogniser = NativeRecogniser::start(command, supervision);
    let started = recogniser.wait_ready(Duration::from_secs(120)).unwrap();
    (recogniser, started)
}

fn request(sound: &[i16], rate: u32) -> Request<'_> {
    Request {
        sound,
        sample_rate: SampleRate(rate),
        language: "en",
        words: &[],
        budget: DurationMs(60_000),
    }
}

/// Decodes a clip a few times; milliseconds of decoding per second of sound.
fn decode_ms_per_second(recogniser: &mut NativeRecogniser, sound: &[i16], rate: u32) -> f64 {
    const RUNS: u32 = 5;
    let started = Instant::now();
    for _ in 0..RUNS {
        recogniser.hear(&request(sound, rate)).unwrap();
    }
    let seconds = sound.len() as f64 / f64::from(rate);
    started.elapsed().as_secs_f64() * 1000.0 / f64::from(RUNS) / seconds
}

/// Kills the worker from outside, as a crash would; returns the time to the next ready worker.
fn restart_after_kill(recogniser: &mut NativeRecogniser, sound: &[i16], rate: u32) -> Duration {
    let id = recogniser.worker_id().unwrap();
    let status = std::process::Command::new("kill")
        .args(["-9", &id.to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let killed = Instant::now();
    let failed = recogniser.hear(&request(sound, rate));
    assert!(failed.is_err(), "a killed worker's job fails");
    recogniser.wait_ready(Duration::from_secs(120)).unwrap();
    let restart = killed.elapsed();
    recogniser.hear(&request(sound, rate)).unwrap();
    restart
}

fn report(engine: &str, started: Duration, per_second: f64, restart: Duration) {
    eprintln!(
        "{engine}: worker ready in {} ms; decoding {per_second:.0} ms per second of sound \
         ({THREADS} threads); next worker ready {} ms after a kill",
        started.as_millis(),
        restart.as_millis()
    );
}

fn contract(
    recogniser: &mut NativeRecogniser,
    sound: Vec<i16>,
    rate: u32,
    expected: Option<String>,
) {
    let input = ContractInput {
        expected,
        budget: DurationMs(30_000),
        ..ContractInput::new(sound, SampleRate(rate), "en")
    };
    assert_eq!(check(recogniser, &SystemClock::new(), &input), Ok(()));
}

fn path(dir: &Path, file: &str) -> String {
    dir.join(file).to_str().unwrap().to_owned()
}

#[cfg(feature = "sherpa")]
fn moonshine_arguments(dir: &Path) -> Vec<String> {
    vec![
        "--engine".into(),
        "moonshine".into(),
        "--languages".into(),
        "en".into(),
        "--threads".into(),
        THREADS.into(),
        "--preprocessor".into(),
        path(dir, "preprocess.onnx"),
        "--encoder".into(),
        path(dir, "encode.int8.onnx"),
        "--uncached-decoder".into(),
        path(dir, "uncached_decode.int8.onnx"),
        "--cached-decoder".into(),
        path(dir, "cached_decode.int8.onnx"),
        "--tokens".into(),
        path(dir, "tokens.txt"),
    ]
}

#[cfg(feature = "sherpa")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the sherpa feature"]
fn moonshine_hears_its_test_speech_and_keeps_the_contract() {
    let dir = moonshine_dir();
    let arguments = moonshine_arguments(&dir);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (mut recogniser, started) = start(&arguments);
    let (sound, rate) = wav(&dir.join("test_wavs").join("0.wav"));
    let expected = said(&dir, "0.wav");
    let heard = recogniser.hear(&request(&sound, rate)).unwrap();
    assert!(!heard.text.is_empty());
    let per_second = decode_ms_per_second(&mut recogniser, &sound, rate);
    let restart = restart_after_kill(&mut recogniser, &sound, rate);
    report(
        "moonshine tiny int8 (sherpa-onnx)",
        started,
        per_second,
        restart,
    );
    contract(&mut recogniser, sound, rate, expected);
}

#[cfg(feature = "sherpa")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the sherpa feature"]
fn moonshine_with_a_speech_detector_hears_nothing_in_silence() {
    let dir = moonshine_dir();
    let mut arguments = moonshine_arguments(&dir);
    arguments.push("--vad".into());
    arguments.push(path(&models(), "silero_vad.onnx"));
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (mut recogniser, _) = start(&arguments);
    let silence = vec![0_i16; 32_000];
    let heard = recogniser.hear(&request(&silence, 16_000)).unwrap();
    assert!(heard.text.is_empty());
    let (sound, rate) = wav(&dir.join("test_wavs").join("0.wav"));
    assert!(
        !recogniser
            .hear(&request(&sound, rate))
            .unwrap()
            .text
            .is_empty()
    );
    let spans = recogniser
        .detect(&sound, SampleRate(rate), DurationMs(10_000))
        .unwrap();
    assert!(!spans.is_empty());
}

#[cfg(feature = "sherpa")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the sherpa feature"]
fn sherpa_silero_finds_speech_and_not_silence() {
    let model = path(&models(), "silero_vad.onnx");
    let arguments = ["--engine", "silero-vad", "--model", &model];
    detector_test(&arguments, Vec::new(), "silero (sherpa-onnx)");
}

#[cfg(feature = "onnx")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the onnx feature"]
fn ort_silero_finds_speech_and_not_silence() {
    let model = path(&models(), "silero_vad.onnx");
    let runtime = path(
        &models(),
        "onnxruntime-linux-x64-1.31.1/lib/libonnxruntime.so",
    );
    let arguments = ["--engine", "silero-onnx", "--model", &model];
    let environment = vec![("ORT_DYLIB_PATH".into(), runtime.into())];
    detector_test(&arguments, environment, "silero (ort)");
}

fn detector_test(arguments: &[&str], environment: Vec<(OsString, OsString)>, engine: &str) {
    let (mut detector, started) = start_with(arguments, environment);
    let (sound, rate) = wav(&moonshine_dir().join("test_wavs").join("0.wav"));
    let at = Instant::now();
    let spans = detector
        .detect(&sound, SampleRate(rate), DurationMs(10_000))
        .unwrap();
    let took = at.elapsed();
    assert!(!spans.is_empty());
    let silence = vec![0_i16; 32_000];
    let none = detector
        .detect(&silence, SampleRate(16_000), DurationMs(10_000))
        .unwrap();
    assert!(none.is_empty());
    eprintln!(
        "{engine}: ready in {} ms; {} stretches in {:.1} s of sound, found in {} ms",
        started.as_millis(),
        spans.len(),
        sound.len() as f64 / f64::from(rate),
        took.as_millis()
    );
}

#[cfg(feature = "whisper")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the whisper feature"]
fn whisper_hears_the_test_speech_and_keeps_the_contract() {
    let model = path(&models(), "ggml-tiny.en.bin");
    let arguments = [
        "--engine",
        "whisper",
        "--languages",
        "en",
        "--threads",
        THREADS,
        "--model",
        &model,
    ];
    let (mut recogniser, started) = start(&arguments);
    let dir = moonshine_dir();
    let (sound, rate) = wav(&dir.join("test_wavs").join("0.wav"));
    let heard = recogniser.hear(&request(&sound, rate)).unwrap();
    assert!(!heard.text.is_empty());
    let per_second = decode_ms_per_second(&mut recogniser, &sound, rate);
    let restart = restart_after_kill(&mut recogniser, &sound, rate);
    report(
        "whisper tiny.en (whisper.cpp)",
        started,
        per_second,
        restart,
    );
    contract(&mut recogniser, sound, rate, said(&dir, "0.wav"));
}

#[cfg(feature = "tflite")]
fn tflite_arguments() -> Vec<String> {
    let models = models();
    vec![
        "--engine".into(),
        "moonshine-tflite".into(),
        "--languages".into(),
        "en".into(),
        "--threads".into(),
        THREADS.into(),
        "--library".into(),
        path(&models, "litert-2.5.0/libLiteRt.so"),
        "--model".into(),
        path(&models, "moonshine_tiny_5s_i8.tflite"),
        "--tokenizer".into(),
        path(&models, "moonshine-tiny-tokenizer.json"),
    ]
}

// covers: REQ-TFLITE-003, REQ-TFLITE-005
#[cfg(feature = "tflite")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the tflite feature"]
fn tflite_moonshine_hears_the_test_speech_and_keeps_the_contract() {
    let arguments = tflite_arguments();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (mut recogniser, started) = start(&arguments);
    let dir = moonshine_dir();
    let (sound, rate) = wav(&dir.join("test_wavs").join("0.wav"));
    let heard = recogniser.hear(&request(&sound, rate)).unwrap();
    assert!(!heard.text.is_empty());
    eprintln!(
        "moonshine-tflite heard {} characters",
        heard.text.char_count()
    );
    let per_second = decode_ms_per_second(&mut recogniser, &sound, rate);
    let restart = restart_after_kill(&mut recogniser, &sound, rate);
    report(
        "moonshine tiny i8 (LiteRT 2.5.0)",
        started,
        per_second,
        restart,
    );
    contract(&mut recogniser, sound, rate, said(&dir, "0.wav"));
}

// covers: REQ-TFLITE-002, REQ-TFLITE-003
#[cfg(feature = "tflite")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the tflite feature"]
fn tflite_moonshine_hears_every_test_clip_and_refuses_other_rates() {
    let arguments = tflite_arguments();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (mut recogniser, _) = start(&arguments);
    let dir = moonshine_dir().join("test_wavs");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".wav"))
        .collect();
    names.sort();
    for name in &names {
        let (sound, rate) = wav(&dir.join(name));
        let answer = recogniser.hear(&request(&sound, rate));
        if rate != 16_000 {
            assert!(
                matches!(answer, Err(shruti_hear::HearFailure::Refused)),
                "{name}"
            );
            continue;
        }
        let heard = answer.unwrap();
        let expected = said(&moonshine_dir(), name).unwrap_or_default();
        eprintln!(
            "moonshine-tflite {name}: {:.1} s, {} of {} expected words heard",
            sound.len() as f64 / f64::from(rate),
            words_found(heard.text.as_str(), &expected),
            expected.split_whitespace().count()
        );
    }
    let empty = recogniser.hear(&request(&[], 16_000));
    assert!(matches!(empty, Err(shruti_hear::HearFailure::EmptyClip)));
}

/// How many of the expected words are in the heard text, ignoring case and punctuation.
fn words_found(heard: &str, expected: &str) -> usize {
    let plain = |text: &str| -> Vec<String> {
        text.split_whitespace()
            .map(|word| {
                word.chars()
                    .filter(|c| c.is_alphanumeric() || *c == '\'')
                    .collect::<String>()
                    .to_lowercase()
            })
            .collect()
    };
    let heard = plain(heard);
    plain(expected)
        .iter()
        .filter(|word| heard.contains(word))
        .count()
}

#[cfg(feature = "tflite")]
#[test]
#[ignore = "needs SHRUTI_MODELS and the tflite feature"]
fn tflite_moonshine_decoding_time_with_one_thread() {
    let mut arguments = tflite_arguments();
    let at = arguments
        .iter()
        .position(|word| word == "--threads")
        .unwrap();
    arguments[at + 1] = "1".into();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let (mut recogniser, started) = start(&arguments);
    let (sound, rate) = wav(&moonshine_dir().join("test_wavs").join("0.wav"));
    let per_second = decode_ms_per_second(&mut recogniser, &sound, rate);
    eprintln!(
        "moonshine tiny i8 (LiteRT 2.5.0), 1 thread: ready in {} ms; decoding {per_second:.0} ms \
         per second of sound",
        started.as_millis()
    );
}
