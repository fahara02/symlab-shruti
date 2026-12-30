//! The real decoder (feature `libopus`): a part encoded with libopus, as a browser's WebCodecs
//! encoder does (20 ms packets, mono, 16 kHz, 24 kbit/s), decodes in the sidecar to exactly the
//! part's samples, close to the original, and the sidecar names the pinned libopus.
#![cfg(feature = "libopus")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    missing_docs,
    unused_results
)]

use std::time::Duration;

use opus::{Application, Bitrate, Channels, Encoder};
use shruti_sankshep_sidecar::{Decode, Decoder, DecoderSettings, Part, SidecarCommand};

const SIDECAR: &str = env!("CARGO_BIN_EXE_shruti-sankshep-sidecar");

/// A two-tone sound, 1.5 s.
fn sound() -> Vec<i16> {
    (0..24_000)
        .map(|n| {
            let t = n as f64 / 16_000.0;
            let value = (t * 440.0 * std::f64::consts::TAU).sin() * 6_000.0
                + (t * 1_250.0 * std::f64::consts::TAU).sin() * 3_000.0;
            value as i16
        })
        .collect()
}

/// The packets of `samples`, then 20 ms of zeros, as Ison feeds its encoder; the pre-skip.
fn encode(samples: &[i16]) -> (Vec<Vec<u8>>, u32) {
    let mut encoder = Encoder::new(16_000, Channels::Mono, Application::Voip).unwrap();
    encoder.set_bitrate(Bitrate::Bits(24_000)).unwrap();
    let lookahead = encoder.get_lookahead().unwrap() as u32;
    let mut input = samples.to_vec();
    input.extend(std::iter::repeat_n(0, 320));
    while input.len() % 320 != 0 {
        input.push(0);
    }
    let packets = input
        .chunks(320)
        .map(|frame| encoder.encode_vec(frame, 1_275).unwrap())
        .collect();
    (packets, lookahead)
}

// covers: REQ-SANKSHEP-015
#[test]
fn a_libopus_part_decodes_to_exactly_its_samples_close_to_the_original() {
    let mut settings = DecoderSettings::new(SidecarCommand::new(SIDECAR, &[]));
    settings.decode_budget = Duration::from_secs(10);
    settings.pinned = Some(format!(
        "libopus {}",
        opus::version().rsplit(' ').next().unwrap()
    ));
    let decoder = Decoder::new(settings);
    let original = sound();
    let (packets, pre_skip) = encode(&original);
    let decoded = decoder
        .decode(Part {
            pre_skip,
            samples: original.len() as u32,
            packets: &packets,
        })
        .unwrap();
    assert_eq!(decoded.len(), original.len());
    let error: f64 = original
        .iter()
        .zip(&decoded)
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum();
    let energy: f64 = original.iter().map(|a| f64::from(*a).powi(2)).sum();
    // Lossy, but the same sound, aligned to the sample: well over 10 dB signal to error.
    assert!(energy / error > 10.0, "signal to error {}", energy / error);
    assert!(decoder.name().unwrap().starts_with("libopus 1.6"));
}
