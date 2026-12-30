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

use shruti_cut::{
    Cut, CutPolicy, CutWhy, Cutter, DetectorSettings, LEAD_IN_MS_DEFAULT,
    LOOK_BACK_MARGIN_MS_DEFAULT, VoicedRule, speech_like,
};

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
    look_back_margin_ms: LOOK_BACK_MARGIN_MS_DEFAULT,
    voiced_rule: VoicedRule::Any,
    lead_in_ms: LEAD_IN_MS_DEFAULT,
};

/// The example policy with a short shortest part, as a host that pays per part might set it.
const SHORT: CutPolicy = CutPolicy {
    min_part_ms: 1_500,
    ..POLICY
};

/// The example policy under the share rule.
const SHARE: CutPolicy = CutPolicy {
    voiced_rule: VoicedRule::Share,
    ..POLICY
};

/// The short policy under the share rule.
const SHARE_SHORT: CutPolicy = CutPolicy {
    voiced_rule: VoicedRule::Share,
    ..SHORT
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

fn cuts_of(samples: &[i16], piece: usize, policy: CutPolicy) -> Vec<Cut> {
    let Ok(mut cutter) = Cutter::new(policy, DetectorSettings::default(), RATE) else {
        return Vec::new();
    };
    let mut cuts = Vec::new();
    for chunk in samples.chunks(piece.max(1)) {
        cuts.extend(cutter.push(chunk));
    }
    cuts.extend(cutter.end());
    cuts
}

/// A part that reaches the hard longest with a quiet frame at 7780..7800 ms and three quiet
/// frames at 7940..8000 ms, inside the default margin.
const QUIET_AT_THE_END: [(bool, u64); 5] = [
    (true, 7_780),
    (false, 20),
    (true, 140),
    (false, 60),
    (true, 1_000),
];

/// One vector case: its name, stretches, seed and policy.
type Case = (&'static str, Vec<(bool, u64)>, u32, CutPolicy);

/// The example policy with another `look_back_margin_ms`.
const fn margin_of(margin: u64) -> CutPolicy {
    CutPolicy {
        look_back_margin_ms: margin,
        ..POLICY
    }
}

/// The vector cases.
fn cases() -> Vec<Case> {
    let margin = POLICY;
    let mut all: Vec<Case> = vec![
        (
            "a long pause after the shortest part",
            vec![(false, 500), (true, 4_500), (false, 1_200), (true, 2_000)],
            1,
            margin,
        ),
        (
            "a breath past the soft longest",
            vec![(true, 7_000), (false, 700), (true, 1_000)],
            2,
            margin,
        ),
        ("the hard longest mid-word", vec![(true, 9_000)], 3, margin),
        (
            "a short pause before the shortest part does not cut",
            vec![(true, 1_000), (false, 1_500), (true, 4_000)],
            4,
            margin,
        ),
        ("only the room", vec![(false, 3_000)], 5, margin),
    ];
    all.extend(margin_cases());
    all.extend(silence_cases());
    all
}

/// The cases of silence merging and the speech-like rule.
fn silence_cases() -> Vec<Case> {
    vec![
        (
            "long silence then speech",
            vec![(false, 14_000), (true, 3_000)],
            9,
            SHARE,
        ),
        (
            "room noise then speech",
            vec![
                (false, 6_000),
                (true, 40),
                (false, 500),
                (true, 40),
                (false, 5_500),
                (true, 3_000),
            ],
            10,
            SHARE_SHORT,
        ),
        (
            "speech, 5 s of silence, speech",
            vec![(true, 3_000), (false, 5_000), (true, 3_000)],
            11,
            SHARE_SHORT,
        ),
        (
            "pure silence for 20 s",
            vec![(false, 20_000)],
            12,
            SHARE_SHORT,
        ),
        (
            "under the any rule silence is still cut at the shortest part",
            vec![(false, 5_000), (true, 2_000)],
            14,
            SHORT,
        ),
        (
            "under the any rule speech, 5 s of silence, speech",
            vec![(true, 3_000), (false, 5_000), (true, 3_000)],
            11,
            SHORT,
        ),
        (
            "a short word in silence stays voiced",
            vec![(false, 3_000), (true, 300), (false, 3_000)],
            13,
            SHARE_SHORT,
        ),
    ]
}

/// The cases of `look_back_margin_ms`.
fn margin_cases() -> Vec<Case> {
    let margin = POLICY;
    vec![
        (
            "the quietest frames at the hard longest are inside the margin",
            QUIET_AT_THE_END.to_vec(),
            6,
            margin,
        ),
        (
            "a quiet frame ending just at the margin is a candidate",
            vec![(true, 7_920), (false, 20), (true, 1_060)],
            7,
            margin,
        ),
        (
            "a quiet frame ending just inside the margin is not",
            vec![(true, 7_940), (false, 20), (true, 1_040)],
            8,
            margin,
        ),
        (
            "a margin as long as the look-back searches every frame",
            QUIET_AT_THE_END.to_vec(),
            6,
            margin_of(300),
        ),
        (
            "no margin searches every frame",
            QUIET_AT_THE_END.to_vec(),
            6,
            margin_of(0),
        ),
    ]
}

// covers: REQ-CUT-001
#[test]
fn the_same_sound_cuts_the_same_however_it_is_split() {
    for (name, stretches, seed, policy) in cases() {
        let samples = sound(&stretches, seed);
        let whole = cuts_of(&samples, samples.len(), policy);
        for piece in [1, 7, 320, 333, 4_096] {
            let cuts = cuts_of(&samples, piece, policy);
            assert_eq!(cuts, whole, "{name}, pieces of {piece}");
        }
    }
}

// covers: REQ-CUT-001, REQ-CUT-002
#[test]
fn parts_follow_the_policy() {
    let ms = |samples: u64| samples * 1_000 / u64::from(RATE);
    for (name, stretches, seed, policy) in cases() {
        let samples = sound(&stretches, seed);
        let cuts = cuts_of(&samples, 320, policy);
        let mut next = 0;
        for cut in &cuts {
            assert_eq!(cut.part_start, next, "{name}: parts follow on");
            next = cut.part_start + cut.length;
            assert!(
                ms(cut.length) <= policy.hard_max_ms,
                "{name}: within the hard longest"
            );
            if cut.why != CutWhy::End && cut.why != CutWhy::HardMax {
                assert!(
                    ms(cut.length) >= policy.min_part_ms,
                    "{name}: not before the shortest"
                );
            }
            assert_eq!(
                u64::from(cut.frames),
                cut.length.div_ceil(320),
                "{name}: frames"
            );
            assert!(cut.voiced_frames <= cut.frames, "{name}: voiced frames");
            assert_eq!(
                cut.voiced,
                policy.voiced_rule.voiced(cut.voiced_frames, cut.frames),
                "{name}: voiced by the rule"
            );
        }
        assert_eq!(
            next,
            u64::try_from(samples.len()).unwrap_or(0),
            "{name}: every sample in a part"
        );
    }
    let room = cuts_of(&sound(&[(false, 3_000)], 5), 320, POLICY);
    assert!(
        room.iter().all(|cut| !cut.voiced),
        "the room alone is never a voice"
    );
    let hard = cuts_of(&sound(&[(true, 9_000)], 3), 320, POLICY);
    assert_eq!(hard.first().map(|cut| cut.why), Some(CutWhy::HardMax));
}

/// The length in milliseconds of the first part cut from these stretches.
fn first_ms(stretches: &[(bool, u64)], seed: u32, margin: u64) -> u64 {
    let cuts = cuts_of(&sound(stretches, seed), 320, margin_of(margin));
    cuts.first()
        .map_or(0, |cut| cut.length * 1_000 / u64::from(RATE))
}

// covers: REQ-CUT-002
#[test]
fn the_look_back_passes_over_its_margin() {
    assert_eq!(
        first_ms(&QUIET_AT_THE_END, 6, 60),
        7_800,
        "the quiet frame before the margin, not the quieter ones in it"
    );
    let ignored = first_ms(&QUIET_AT_THE_END, 6, 300);
    assert!(
        (7_960..=8_000).contains(&ignored),
        "a margin of the whole look-back searches every frame: {ignored}"
    );
    assert_eq!(first_ms(&QUIET_AT_THE_END, 6, 0), ignored, "as no margin");
    let at = [(true, 7_920), (false, 20), (true, 1_060)];
    assert_eq!(
        first_ms(&at, 7, 60),
        7_940,
        "a frame ending 60 ms before is a candidate"
    );
    let inside = [(true, 7_940), (false, 20), (true, 1_040)];
    assert!(
        first_ms(&inside, 8, 60) <= 7_940,
        "a frame ending 40 ms before is not"
    );
    let refused = CutPolicy {
        look_back_margin_ms: 1_001,
        ..POLICY
    };
    assert_eq!(
        refused.check().map_err(|error| error.field()),
        Err("lookBackMarginMs")
    );
}

/// Writes or checks `tests/vectors.json`. With SHRUTI_CUT_WRITE=1 it writes them.
// covers: REQ-CUT-003
#[test]
fn the_vectors_file_matches() {
    let mut text = String::from(concat!(
        "{\n  \"rate\": 16000,\n  \"policy\": { \"minPartMs\": 4000, ",
        "\"breathMs\": 650, \"longPauseMs\": 1000, \"softMaxMs\": 650",
        "0, \"hardMaxMs\": 8000, \"gapMs\": 200, \"lookBa",
        "ckMs\": 300, \"voicedRule\": \"any\", \"leadInMs\": 100 },\n  ",
        "\"detector\": { \"ratioPercent",
        "\": 300, \"levelMin\": 300 },\n  \"cases\": [\n",
    ));
    let all = cases();
    for (index, (name, stretches, seed, policy)) in all.iter().enumerate() {
        let cuts = cuts_of(&sound(stretches, *seed), 320, *policy);
        let stretches: Vec<String> = stretches
            .iter()
            .map(|(voice, ms)| format!("[{voice}, {ms}]"))
            .collect();
        let cuts: Vec<String> = cuts
            .iter()
            .map(|cut| {
                format!(
                    "[{}, {}, {}, {}, {}, \"{}\"]",
                    cut.part_start,
                    cut.length,
                    cut.voiced,
                    cut.voiced_frames,
                    cut.frames,
                    cut.why.name()
                )
            })
            .collect();
        let comma = if index + 1 == all.len() { "" } else { "," };
        let margin = overrides(policy);
        text.push_str(&format!(
            concat!(
                "    {{ \"name\": \"{name}\", \"seed\": {seed}{margin}, \"stretches\"",
                ": [{}], \"cuts\": [{}] }}{comma}\n",
            ),
            stretches.join(", "),
            cuts.join(", "),
            name = name,
            seed = seed,
            margin = margin,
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

/// A case's policy where it differs from the example's, as JSON (`, "policy": {..}`), or nothing.
fn overrides(policy: &CutPolicy) -> String {
    let mut changed = Vec::new();
    if policy.min_part_ms != POLICY.min_part_ms {
        changed.push(format!("\"minPartMs\": {}", policy.min_part_ms));
    }
    if policy.look_back_margin_ms != POLICY.look_back_margin_ms {
        changed.push(format!(
            "\"lookBackMarginMs\": {}",
            policy.look_back_margin_ms
        ));
    }
    if policy.voiced_rule != POLICY.voiced_rule {
        changed.push(format!("\"voicedRule\": \"{}\"", policy.voiced_rule.name()));
    }
    let rest = CutPolicy {
        min_part_ms: POLICY.min_part_ms,
        look_back_margin_ms: POLICY.look_back_margin_ms,
        voiced_rule: POLICY.voiced_rule,
        ..*policy
    };
    assert_eq!(
        rest, POLICY,
        "a vector case changes only the fields written"
    );
    if changed.is_empty() {
        String::new()
    } else {
        format!(", \"policy\": {{ {} }}", changed.join(", "))
    }
}

/// `lead_in_ms` is checked against its bounds.
// covers: REQ-CUT-005
#[test]
fn the_lead_in_is_bounded() {
    let field = |lead_in_ms| {
        CutPolicy {
            lead_in_ms,
            ..SHORT
        }
        .check()
        .map_err(|error| error.field())
    };
    assert_eq!(field(0), Ok(()));
    assert_eq!(field(500), Ok(()));
    assert_eq!(field(501), Err("leadInMs"));
    let tight = CutPolicy {
        min_part_ms: 200,
        soft_max_ms: 200,
        lead_in_ms: 200,
        ..POLICY
    };
    assert_eq!(
        tight.check().map_err(|error| error.field()),
        Err("leadInMs")
    );
}

/// The cuts of a case by name, at 320 samples a piece.
fn cuts_named(wanted: &str) -> Vec<Cut> {
    cases()
        .into_iter()
        .find(|(name, ..)| *name == wanted)
        .map(|(_, stretches, seed, policy)| cuts_of(&sound(&stretches, seed), 320, policy))
        .unwrap_or_default()
}

// covers: REQ-CUT-004, REQ-CUT-005
#[test]
fn silence_is_merged_and_never_voiced() {
    let silence = cuts_named("pure silence for 20 s");
    let whys: Vec<CutWhy> = silence.iter().map(|cut| cut.why).collect();
    assert_eq!(whys, [CutWhy::Silence, CutWhy::Silence, CutWhy::End]);
    assert!(
        silence.iter().all(|cut| !cut.voiced),
        "silence is not voiced"
    );
    let lengths: Vec<u64> = silence.iter().map(|cut| cut.length).collect();
    assert_eq!(
        lengths,
        [128_000, 128_000, 64_000],
        "at most hard_max_ms each"
    );
    let word = cuts_named("a short word in silence stays voiced");
    let voiced: Vec<(bool, CutWhy)> = word.iter().map(|cut| (cut.voiced, cut.why)).collect();
    assert_eq!(
        voiced,
        [
            (false, CutWhy::Silence),
            (true, CutWhy::LongPause),
            (false, CutWhy::End)
        ]
    );
    let first = word.first().map_or(0, |cut| cut.length);
    assert_eq!(first, 2_900 * 16, "cut lead_in_ms before the voice");
    let wanted = [
        ("room noise then speech", [false, false, true]),
        ("speech, 5 s of silence, speech", [true, false, true]),
    ];
    assert!(speech_like(15, 75) && speech_like(1, 20) && !speech_like(1, 21));
    for (name, voiced) in wanted {
        let cuts = cuts_named(name);
        let heard: Vec<bool> = cuts.iter().map(|cut| cut.voiced).collect();
        assert_eq!(heard, voiced, "{name}");
        let silent = cuts.get(1).map(|cut| cut.why);
        assert_eq!(
            silent,
            Some(CutWhy::Silence),
            "{name}: the silence is one part"
        );
    }
}

// covers: REQ-CUT-004, REQ-CUT-005
#[test]
fn the_any_rule_cuts_as_before() {
    let silence = cuts_named("under the any rule silence is still cut at the shortest part");
    let silent: Vec<(u64, bool, CutWhy)> = silence
        .iter()
        .take(3)
        .map(|cut| (cut.length, cut.voiced, cut.why))
        .collect();
    let part = (1_500 * 16, false, CutWhy::LongPause);
    assert_eq!(
        silent,
        [part, part, part],
        "a part of silence every min_part_ms"
    );
    assert!(
        silence.iter().all(|cut| cut.frames > 0),
        "counts are given under the any rule too"
    );
    assert_eq!(VoicedRule::default(), VoicedRule::Any);
    assert!(VoicedRule::Any.voiced(1, 1_000) && !VoicedRule::Share.voiced(1, 1_000));
}
