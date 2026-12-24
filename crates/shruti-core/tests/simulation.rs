//! The seeded simulator: whole dictations with every fault the world can make, checked at every
//! step. `SHRUTI_SEEDS` sets how many runs (default 2000), `SHRUTI_SEED` runs one seed alone.
//! A failure names its seed.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(clippy::arithmetic_side_effects, clippy::as_conversions, missing_docs)]
#![allow(clippy::print_stdout)]

mod support;

use support::checks::SITUATIONS;
use support::world::World;

fn seeds() -> std::ops::Range<u64> {
    if let Some(seed) = std::env::var("SHRUTI_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        return seed..seed + 1;
    }
    let count = std::env::var("SHRUTI_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2_000);
    0..count
}

// covers: REQ-SIM-001, REQ-ACC-001, REQ-ORDER-001, REQ-USER-001, REQ-DOUBT-001, REQ-SAME-001
#[test]
fn seeded_dictations_keep_every_guarantee() {
    let mut steps = 0;
    let mut phrases = 0;
    let mut parts = 0;
    let mut seen = std::collections::BTreeSet::new();
    for seed in seeds() {
        let outcome = World::new(seed, 5).run();
        steps += outcome.steps;
        phrases += outcome.phrases;
        parts += outcome.parts;
        seen.extend(outcome.seen);
    }
    if seeds().count() >= 1_000 {
        let never: Vec<&str> = SITUATIONS
            .iter()
            .copied()
            .filter(|s| !seen.contains(s))
            .collect();
        assert!(never.is_empty(), "situations no seed reached: {never:?}");
    }
    println!(
        "simulated {} seeds: {parts} parts, {phrases} phrases, {steps} steps",
        seeds().count()
    );
}

// covers: REQ-SAME-001
#[test]
fn the_same_seed_gives_the_same_bytes() {
    for seed in seeds().take(200) {
        let first = World::new(seed, 0).run();
        let second = World::new(seed, 0).run();
        assert_eq!(first, second, "seed {seed}: two runs differ");
    }
}
