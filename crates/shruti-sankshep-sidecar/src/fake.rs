//! The fake codec every test of Sankshep shares (Ison's, the browser's, Maya's and the hub's): a
//! fake packet is `SKF0` and the 16-bit little-endian samples of up to 20 ms (320 samples), so a
//! test can carry sound through the whole path, sample for sample, with no libopus anywhere.

use crate::wire::{Reply, Request};

/// What a fake packet starts with.
pub const MAGIC: &[u8; 4] = b"SKF0";
/// Samples in one fake packet at most: 20 ms at 16 kHz.
pub const PACKET_SAMPLES: usize = 320;

/// The fake packets of these samples.
#[must_use]
pub fn encode(samples: &[i16]) -> Vec<Vec<u8>> {
    samples
        .chunks(PACKET_SAMPLES)
        .map(|chunk| {
            let mut packet = MAGIC.to_vec();
            for sample in chunk {
                packet.extend_from_slice(&sample.to_le_bytes());
            }
            packet
        })
        .collect()
}

/// The samples of fake packets, all of them; `None` when one is not a fake packet.
#[must_use]
pub fn decode_all(packets: &[Vec<u8>]) -> Option<Vec<i16>> {
    let mut out = Vec::new();
    for packet in packets {
        let body = packet.strip_prefix(MAGIC)?;
        if body.len() % 2 != 0 {
            return None;
        }
        out.extend(
            body.chunks_exact(2)
                .filter_map(|pair| <[u8; 2]>::try_from(pair).ok())
                .map(i16::from_le_bytes),
        );
    }
    Some(out)
}

/// What a fake decoder answers a request: the samples from the pre-skip on, exactly as many as
/// asked for, or a refusal when a packet is not fake or the sound is too short.
#[must_use]
pub fn answer(request: &Request) -> Reply {
    let id = request.id;
    let Some(all) = decode_all(&request.packets) else {
        return Reply::Refused { id };
    };
    trimmed(&all, request.pre_skip, request.samples)
        .map_or(Reply::Refused { id }, |pcm| Reply::Decoded { id, pcm })
}

/// `decoded[pre_skip .. pre_skip + samples]`, when the sound is long enough.
#[must_use]
pub fn trimmed(decoded: &[i16], pre_skip: u32, samples: u32) -> Option<Vec<i16>> {
    let start = usize::try_from(pre_skip).ok()?;
    let end = start.checked_add(usize::try_from(samples).ok()?)?;
    decoded.get(start..end).map(<[i16]>::to_vec)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::as_conversions)]
mod tests {
    use super::*;

    // covers: REQ-SANKSHEP-012
    #[test]
    fn the_fake_codec_carries_samples_exactly_and_refuses_what_it_cannot() {
        let samples: Vec<i16> = (0..1_000)
            .map(|n| (n * 37 % 2_000 - 1_000) as i16)
            .collect();
        let packets = encode(&samples);
        assert_eq!(packets.len(), 4);
        let request = Request {
            id: 3,
            pre_skip: 0,
            samples: 1_000,
            packets: packets.clone(),
        };
        assert_eq!(
            answer(&request),
            Reply::Decoded {
                id: 3,
                pcm: samples.clone()
            }
        );
        let long = Request {
            samples: 1_001,
            ..request.clone()
        };
        assert_eq!(answer(&long), Reply::Refused { id: 3 });
        let foreign = Request {
            packets: vec![vec![0x78, 1, 2]],
            ..request
        };
        assert_eq!(answer(&foreign), Reply::Refused { id: 3 });
        assert_eq!(trimmed(&samples, 10, 5).unwrap(), samples[10..15].to_vec());
    }
}
