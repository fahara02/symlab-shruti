//! A real model through the bench: Moonshine (tiny, English) in a `shruti-native` worker hears
//! the test speech that comes with it, the 8 kHz clip changed to 16 kHz by the bench. Ignored by
//! default: it needs the models fetched by `crates/shruti-native/scripts/fetch-models.sh` into
//! `$SHRUTI_MODELS` and the worker built with the `sherpa` feature. On the build machine:
//!
//! ```sh
//! sh crates/shruti-native/scripts/fetch-models.sh /w/target/models
//! cargo build -p shruti-native --features sherpa --bin shruti-native-worker
//! SHRUTI_MODELS=/w/target/models cargo test -p shruti-bench --test models \
//!     -- --ignored --nocapture
//! ```
//!
//! `SHRUTI_NATIVE_WORKER` names the worker when it is not `target/debug/shruti-native-worker`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::print_stderr,
    missing_docs,
    unused_results
)]

use std::path::{Path, PathBuf};
use std::process::Command;

const BINARY: &str = env!("CARGO_BIN_EXE_shruti-bench");

fn models() -> PathBuf {
    PathBuf::from(std::env::var("SHRUTI_MODELS").expect("SHRUTI_MODELS names the model folder"))
}

fn worker() -> PathBuf {
    std::env::var("SHRUTI_NATIVE_WORKER").map_or_else(
        |_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/shruti-native-worker"),
        PathBuf::from,
    )
}

/// The words said in each test wav, from the model's own `trans.txt`.
fn said(dir: &Path) -> Vec<(String, String)> {
    let listing = std::fs::read_to_string(dir.join("test_wavs").join("trans.txt")).unwrap();
    listing
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .map(|(name, words)| (name.to_owned(), words.trim().to_owned()))
        .collect()
}

fn manifest(dir: &Path) -> String {
    let file = |name: &str| dir.join(name).to_str().unwrap().replace('\\', "/");
    let mut text = String::from(
        "[bench]\nbudget_ms = 60000\n\n[[languages]]\ncode = \"en\"\n\
         decisive = [\"not\", \"no\", \"left\", \"right\"]\n\n",
    );
    for (name, words) in said(dir) {
        let sound = file(&format!("test_wavs/{name}"));
        text.push_str(&format!(
            "[[clips]]\nname = \"{name}\"\nsound = \"{sound}\"\nlanguage = \"en\"\n\
             said = \"{words}\"\n\n"
        ));
    }
    text.push_str(&format!(
        "[recognisers.moonshine-tiny]\nkind = \"native\"\nworker = \"{}\"\nstart_seconds = 120\n\
         arguments = [\"--engine\", \"moonshine\", \"--languages\", \"en\", \"--threads\", \"4\",\n\
         \"--preprocessor\", \"{}\", \"--encoder\", \"{}\",\n\
         \"--uncached-decoder\", \"{}\", \"--cached-decoder\", \"{}\", \"--tokens\", \"{}\"]\n",
        worker().to_str().unwrap().replace('\\', "/"),
        file("preprocess.onnx"),
        file("encode.int8.onnx"),
        file("uncached_decode.int8.onnx"),
        file("cached_decode.int8.onnx"),
        file("tokens.txt"),
    ));
    text
}

// covers: REQ-BENCH-001, REQ-BENCH-005, REQ-BENCH-006
#[test]
#[ignore = "needs SHRUTI_MODELS and a worker built with the sherpa feature"]
fn moonshine_is_measured_on_its_test_speech() {
    let dir = models().join("sherpa-onnx-moonshine-tiny-en-int8");
    let folder = std::env::temp_dir().join(format!("shruti-bench-models-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("bench.toml"), manifest(&dir)).unwrap();
    let report = folder.join("report.json");
    let output = Command::new(BINARY)
        .arg(folder.join("bench.toml"))
        .arg("--json")
        .arg(&report)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    eprintln!("{stdout}{stderr}");
    assert!(output.status.success());

    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let row = &json["rows"][0];
    assert_eq!(row["clips"], 3);
    assert_eq!(row["heard"], 3, "every clip heard, the 8 kHz one at 16 kHz");
    let word_error = row["wordErrorPermille"].as_u64().unwrap();
    assert!(
        word_error < 300,
        "word error rate {word_error} per thousand"
    );
    assert!(row["msPerSecondP95"].as_u64().is_some());
}
