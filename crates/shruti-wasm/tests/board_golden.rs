//! The board's JSON after every call of a scripted dictation is the same, byte for byte, as the
//! release before gave (REQ-PERF-001): reading the board faster changed nothing it says.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::print_stdout,
    missing_docs,
    unused_results
)]

#[path = "common/driver.rs"]
mod driver;

use shruti_core::fnv1a;

/// The digest of every board JSON of the script, joined by newlines. Pinned first as 0.1.0
/// gave it (the fast writer changed no byte); pinned again for 1.0.0-rc.1, whose board adds
/// `spokenOrder` and each question's `text`, and for 1.0.0-rc.2, which adds `changedReadings`
/// and `changesNotMade`: keys only added.
const GOLDEN: u64 = 0x1809_8a86_5fee_a630;

// covers: REQ-PERF-001
#[test]
fn the_board_json_of_every_call_is_what_the_release_before_gave() {
    let mut boards = String::new();
    let mut count = 0;
    let mut driver = driver::Driver::new(|engine| {
        boards.push_str(&engine.board());
        boards.push('\n');
        count += 1;
    });
    driver.script();
    drop(driver);
    let digest = fnv1a(boards.as_bytes());
    println!(
        "{count} boards, {} bytes, digest {digest:#018x}",
        boards.len()
    );
    assert_eq!(digest, GOLDEN, "{count} boards");
}
