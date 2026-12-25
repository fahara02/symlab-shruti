//! A file journal's file with any bytes in it, as after a crash, a full disk or tampering. Reading
//! its records, trimming a last record cut short and reading again must give typed errors, never
//! a panic, and trimming must not change the records that read.
#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use shruti_server::journal::read_back;
use shruti_server::{DictationId, FileJournal, Journal};

/// One folder per fuzzing process.
fn folder() -> &'static PathBuf {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        std::env::temp_dir().join(format!("shruti-fuzz-journal-{}", std::process::id()))
    })
}

fuzz_target!(|bytes: &[u8]| {
    let Some(id) = DictationId::parse("fuzzed") else {
        return;
    };
    let Ok(mut journal) = FileJournal::open(folder()) else {
        return;
    };
    let path = folder().join("fuzzed.journal");
    if std::fs::write(&path, bytes).is_err() {
        return;
    }
    let before = journal.records(&id);
    let trimmed = journal.trim(&id);
    let after = journal.records(&id);
    if let (Ok(before), Ok(())) = (&before, &trimmed) {
        assert_eq!(
            after.as_ref().ok(),
            Some(before),
            "trim keeps every whole record"
        );
    }
    let _events = read_back(&mut journal, &id);
    let _listed = journal.dictations();
});
