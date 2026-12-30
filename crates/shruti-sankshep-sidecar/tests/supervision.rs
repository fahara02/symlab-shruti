//! Supervision with the fake sidecar that crashes, hangs and answers garbage: each fault comes
//! back as a failure in time, the next part is decoded by a new sidecar, and the restart budget
//! and the pin hold. No libopus needed.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    missing_docs,
    unused_results
)]

use std::time::{Duration, Instant};

use shruti_sankshep_sidecar::fake::encode;
use shruti_sankshep_sidecar::{
    Decode, DecodeError, Decoder, DecoderSettings, Part, SidecarCommand,
};

const FAKE: &str = env!("CARGO_BIN_EXE_shruti-sankshep-fake");

fn decoder(behaviour: &[&str]) -> Decoder {
    let mut settings = DecoderSettings::new(SidecarCommand::new(FAKE, behaviour));
    settings.decode_budget = Duration::from_millis(800);
    settings.start_budget = Duration::from_secs(5);
    settings.pause_min = Duration::from_millis(1);
    settings.pause_max = Duration::from_millis(2);
    Decoder::new(settings)
}

fn tone(count: usize) -> Vec<i16> {
    (0..count).map(|n| ((n % 64) as i16 - 32) * 100).collect()
}

fn decode(decoder: &Decoder, samples: &[i16]) -> Result<Vec<i16>, DecodeError> {
    let packets = encode(samples);
    decoder.decode(Part {
        pre_skip: 0,
        samples: samples.len() as u32,
        packets: &packets,
    })
}

// covers: REQ-SANKSHEP-013
#[test]
fn a_part_is_decoded_sample_for_sample_and_a_refusal_keeps_the_sidecar() {
    let decoder = decoder(&["echo"]);
    let sound = tone(16_000);
    assert_eq!(decode(&decoder, &sound).unwrap(), sound);
    let packets = encode(&sound);
    let short = decoder.decode(Part {
        pre_skip: 0,
        samples: 16_001,
        packets: &packets,
    });
    assert_eq!(short, Err(DecodeError::Refused));
    assert_eq!(decode(&decoder, &sound).unwrap(), sound);
    let counts = decoder.counts();
    assert_eq!((counts.starts, counts.decoded, counts.refused), (1, 2, 1));
    assert_eq!(decoder.name().as_deref(), Some("fake 1"));
}

// covers: REQ-SANKSHEP-013
#[test]
fn a_crash_a_hang_garbage_or_a_wrong_answer_fails_in_time_and_the_sidecar_is_replaced() {
    for (behaviour, failure) in [
        ("crash", DecodeError::Crashed),
        ("hang", DecodeError::TimedOut),
        ("garbage", DecodeError::Broken),
        ("wrong-id", DecodeError::Broken),
    ] {
        let decoder = decoder(&[behaviour]);
        let began = Instant::now();
        assert_eq!(decode(&decoder, &tone(320)), Err(failure), "{behaviour}");
        assert!(began.elapsed() < Duration::from_secs(4), "{behaviour}");
        std::thread::sleep(Duration::from_millis(5));
        // The next part goes to a new sidecar (which misbehaves the same way).
        assert_eq!(decode(&decoder, &tone(320)), Err(failure), "{behaviour}");
        assert_eq!(decoder.counts().starts, 2, "{behaviour}");
    }
}

// covers: REQ-SANKSHEP-013
#[test]
fn a_sidecar_that_crashed_once_is_replaced_and_the_next_part_decodes() {
    let marker = std::env::temp_dir().join(format!("sankshep-once-{}", std::process::id()));
    let _gone = std::fs::remove_file(&marker);
    let decoder = decoder(&["crash-once", marker.to_str().unwrap()]);
    assert_eq!(decode(&decoder, &tone(640)), Err(DecodeError::Crashed));
    std::thread::sleep(Duration::from_millis(5));
    let sound = tone(640);
    assert_eq!(decode(&decoder, &sound).unwrap(), sound);
    let _gone = std::fs::remove_file(&marker);
}

// covers: REQ-SANKSHEP-014
#[test]
fn starts_are_bounded_a_missing_sidecar_is_unavailable_and_the_pin_holds() {
    let mut settings = DecoderSettings::new(SidecarCommand::new(FAKE, &["crash"]));
    settings.starts_max = 2;
    settings.pause_min = Duration::from_millis(1);
    settings.pause_max = Duration::from_millis(1);
    let bounded = Decoder::new(settings);
    for _ in 0..2 {
        assert_eq!(decode(&bounded, &tone(320)), Err(DecodeError::Crashed));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(decode(&bounded, &tone(320)), Err(DecodeError::Unavailable));
    assert_eq!(bounded.counts().starts, 2);

    let missing = decoder_at("/no/such/sidecar", &[]);
    assert_eq!(decode(&missing, &tone(320)), Err(DecodeError::Unavailable));
    let silent = decoder(&["no-ready"]);
    assert_eq!(decode(&silent, &tone(320)), Err(DecodeError::Unavailable));

    let mut pinned = DecoderSettings::new(SidecarCommand::new(FAKE, &["other-name"]));
    pinned.pinned = Some("fake 1".to_owned());
    let pinned = Decoder::new(pinned);
    assert_eq!(decode(&pinned, &tone(320)), Err(DecodeError::Unavailable));
}

// covers: REQ-SANKSHEP-014
#[test]
fn a_part_out_of_bounds_is_refused_before_anything_is_sent() {
    let decoder = decoder(&["echo"]);
    let packets = vec![vec![0_u8; 2_000]];
    let wide = decoder.decode(Part {
        pre_skip: 0,
        samples: 320,
        packets: &packets,
    });
    assert!(matches!(wide, Err(DecodeError::Unfit(_))));
    assert_eq!(decoder.counts().starts, 0);
}

fn decoder_at(program: &str, arguments: &[&str]) -> Decoder {
    Decoder::new(DecoderSettings::new(SidecarCommand::new(
        program, arguments,
    )))
}
