//! The cutter's rules, and the vectors the JavaScript port is checked against.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::type_complexity,
    clippy::cognitive_complexity,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    missing_docs,
    unused_results
)]

use shruti_cut::{Cut, CutPolicy, CutWhy, Cutter, DetectorSettings};

const RATE: u32 = 16_000;

/// The example policy of the vectors (a host's values, not defaults).
const POLICY: CutPolicy = CutPolicy {
    min_part_ms: 4_000,
    breath_ms: 650,
    long_pause_ms: 1_000,
    soft_max_ms: 6_500,
    hard_max_ms: 8_000,
    gap_ms: 200,
    look_back_ms: 300,
};

/// A sound made of stretches: `true` a voice (loud), `false` the room (quiet). The same
/// generator, a 32-bit linear congruential one, is in the JavaScript port's test.
fn sound(stretches: &[(bool, u64)], seed: u32) -> Vec<i16> {
    let mut state = seed;
    let mut samples = Vec::new();
    for (voice, ms) in stretches {
        let count = ms.saturating_mul(u64::from(RATE)) / 1_000;
        let size: i32 = if *voice { 6_000 } else { 120 };
        for _ in 0..count {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let spread = i32::try_from(state >> 17).unwrap_or(0) % (size * 2 + 1);
            samples.push(i16::try_from(spread - size).unwrap_or(0));
        }
    }
    samples
}

fn cuts_of(samples: &[i16], piece: usize) -> Vec<Cut> {
    let Ok(mut cutter) = Cutter::new(POLICY, DetectorSettings::default(), RATE) else {
        return Vec::new();
    };
    let mut cuts = Vec::new();
    for chunk in samples.chunks(piece.max(1)) {
        cuts.extend(cutter.push(chunk));
    }
    cuts.extend(cutter.end());
    cuts
}

/// The vector cases: stretches and seed.
fn cases() -> Vec<(&'static str, Vec<(bool, u64)>, u32)> {
    vec![
        (
            "a long pause after the shortest part",
            vec![(false, 500), (true, 4_500), (false, 1_200), (true, 2_000)],
            1,
        ),
        (
            "a breath past the soft longest",
            vec![(true, 7_000), (false, 700), (true, 1_000)],
            2,
        ),
        ("the hard longest mid-word", vec![(true, 9_000)], 3),
        (
            "a short pause before the shortest part does not cut",
            vec![(true, 1_000), (false, 1_500), (true, 4_000)],
            4,
        ),
        ("only the room", vec![(false, 3_000)], 5),
    ]
}

// covers: REQ-CUT-001
#[test]
fn the_same_sound_cuts_the_same_however_it_is_split() {
    for (name, stretches, seed) in cases() {
        let samples = sound(&stretches, seed);
        let whole = cuts_of(&samples, samples.len());
        for piece in [1, 7, 320, 333, 4_096] {
            assert_eq!(cuts_of(&samples, piece), whole, "{name}, pieces of {piece}");
        }
    }
}

// covers: REQ-CUT-001, REQ-CUT-002
#[test]
fn parts_follow_the_policy() {
    let ms = |samples: u64| samples * 1_000 / u64::from(RATE);
    for (name, stretches, seed) in cases() {
        let samples = sound(&stretches, seed);
        let cuts = cuts_of(&samples, 320);
        let mut next = 0;
        for cut in &cuts {
            assert_eq!(cut.part_start, next, "{name}: parts follow on");
            next = cut.part_start + cut.length;
            assert!(
                ms(cut.length) <= POLICY.hard_max_ms,
                "{name}: within the hard longest"
            );
            if cut.why != CutWhy::End && cut.why != CutWhy::HardMax {
                assert!(
                    ms(cut.length) >= POLICY.min_part_ms,
                    "{name}: not before the shortest"
                );
            }
        }
        assert_eq!(
            next,
            u64::try_from(samples.len()).unwrap_or(0),
            "{name}: every sample in a part"
        );
    }
    let room = cuts_of(&sound(&[(false, 3_000)], 5), 320);
    assert!(
        room.iter().all(|cut| !cut.voiced),
        "the room alone is never a voice"
    );
    let hard = cuts_of(&sound(&[(true, 9_000)], 3), 320);
    assert_eq!(hard.first().map(|cut| cut.why), Some(CutWhy::HardMax));
}

/// Writes or checks `tests/vectors.json`. With SHRUTI_CUT_WRITE=1 it writes them.
// covers: REQ-CUT-003
#[test]
fn the_vectors_file_matches() {
    let mut text = String::from(concat!(
        "{\n  \"rate\": 16000,\n  \"policy\": { \"minPartMs\": 4000, ",
        "\"breathMs\": 650, \"longPauseMs\": 1000, \"softMaxMs\": 650",
        "0, \"hardMaxMs\": 8000, \"gapMs\": 200, \"lookBa",
        "ckMs\": 300 },\n  \"detector\": { \"ratioPercent",
        "\": 300, \"levelMin\": 300 },\n  \"cases\": [\n",
    ));
    let all = cases();
    for (index, (name, stretches, seed)) in all.iter().enumerate() {
        let cuts = cuts_of(&sound(stretches, *seed), 320);
        let stretches: Vec<String> = stretches
            .iter()
            .map(|(voice, ms)| format!("[{voice}, {ms}]"))
            .collect();
        let cuts: Vec<String> = cuts
            .iter()
            .map(|cut| {
                format!(
                    "[{}, {}, {}, \"{}\"]",
                    cut.part_start,
                    cut.length,
                    cut.voiced,
                    cut.why.name()
                )
            })
            .collect();
        let comma = if index + 1 == all.len() { "" } else { "," };
        text.push_str(&format!(
            concat!(
                "    {{ \"name\": \"{name}\", \"seed\": {seed}, \"stretches\"",
                ": [{}], \"cuts\": [{}] }}{comma}\n",
            ),
            stretches.join(", "),
            cuts.join(", "),
            name = name,
            seed = seed,
            comma = comma,
        ));
    }
    text.push_str("  ]\n}\n");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.json");
    if std::env::var("SHRUTI_CUT_WRITE").is_ok_and(|value| value == "1") {
        let written = std::fs::write(path, &text);
        assert!(written.is_ok(), "write the vectors");
    }
    let kept = std::fs::read_to_string(path).unwrap_or_default();
    assert_eq!(
        kept, text,
        "tests/vectors.json is out of date: run with SHRUTI_CUT_WRITE=1"
    );
}
