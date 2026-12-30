//! The container a Sankshep part is kept in: Ogg with the Opus mapping (RFC 7845), written from
//! the packets exactly as the browser sent them, never encoded again. The identification header
//! carries the pre-skip; the last page's granule position trims the end, so a player decodes
//! exactly the part's samples. Also the part's digest over its packets, `compressedSha256`.

/// The stream's serial number: one stream per file, so any fixed number will do.
const SERIAL: u32 = 0x5348_5254;
/// Packets put on one page at most (about a second of 20 ms packets).
const PACKETS_PER_PAGE: usize = 50;
/// The vendor string of the comment header.
const VENDOR: &[u8] = b"shruti-sankshep";
/// Page flag: the first page of the stream.
const FIRST_PAGE: u8 = 0x02;
/// Page flag: the last page of the stream.
const LAST_PAGE: u8 = 0x04;

/// What the identification header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Samples at 16 kHz to drop at the start.
    pub pre_skip: u32,
    /// The part's samples at 16 kHz after the pre-skip.
    pub samples: u32,
}

/// The MIME type of the file.
pub const MIME: &str = "audio/ogg; codecs=opus";

/// The Ogg file of a part's packets: mono, 16 kHz input, granule positions at 48 kHz.
#[must_use]
pub fn mux(head: Head, packets: &[Vec<u8>]) -> Vec<u8> {
    let pre_skip_48k = head.pre_skip.saturating_mul(3);
    let end = u64::from(pre_skip_48k).saturating_add(u64::from(head.samples).saturating_mul(3));
    let mut writer = Writer::default();
    writer.page(&[opus_head(pre_skip_48k)], 0, FIRST_PAGE);
    writer.page(&[opus_tags()], 0, 0);
    let mut granule = u64::from(pre_skip_48k);
    let pages: Vec<&[Vec<u8>]> = packets.chunks(PACKETS_PER_PAGE).collect();
    let last = pages.len().saturating_sub(1);
    for (number, page) in pages.into_iter().enumerate() {
        let played: u64 = page.iter().map(|packet| packet_samples_48k(packet)).sum();
        granule = granule.saturating_add(played).min(end);
        let (position, flags) = if number == last {
            (end, LAST_PAGE)
        } else {
            (granule, 0)
        };
        writer.page(page, position, flags);
    }
    writer.bytes
}

/// The identification header: version 1, one channel, the pre-skip at 48 kHz, 16 kHz input, no
/// gain, mapping family 0.
fn opus_head(pre_skip_48k: u32) -> Vec<u8> {
    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(1);
    let skip = u16::try_from(pre_skip_48k).unwrap_or(u16::MAX);
    head.extend_from_slice(&skip.to_le_bytes());
    head.extend_from_slice(&16_000_u32.to_le_bytes());
    head.extend_from_slice(&0_i16.to_le_bytes());
    head.push(0);
    head
}

/// The comment header: the vendor and no comment.
fn opus_tags() -> Vec<u8> {
    let mut tags = b"OpusTags".to_vec();
    let vendor = u32::try_from(VENDOR.len()).unwrap_or(0);
    tags.extend_from_slice(&vendor.to_le_bytes());
    tags.extend_from_slice(VENDOR);
    tags.extend_from_slice(&0_u32.to_le_bytes());
    tags
}

/// The samples at 48 kHz a packet holds, from its table-of-contents byte (RFC 6716, 3.1).
#[must_use]
pub fn packet_samples_48k(packet: &[u8]) -> u64 {
    let Some(&toc) = packet.first() else {
        return 0;
    };
    let config = toc.wrapping_shr(3);
    let frame: u64 = match config {
        0..=11 => [480, 960, 1_920, 2_880]
            .get(usize::from(config & 3))
            .copied()
            .unwrap_or(960),
        12..=15 => {
            if config & 1 == 0 {
                480
            } else {
                960
            }
        }
        _ => [120, 240, 480, 960]
            .get(usize::from(config & 3))
            .copied()
            .unwrap_or(960),
    };
    let frames: u64 = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => packet.get(1).map_or(0, |count| u64::from(count & 0x3F)),
    };
    frame.saturating_mul(frames)
}

/// The SHA-256, in lowercase hex, of a part's packets as sent: each packet's length (`u16`,
/// little-endian) then its bytes, in order. A phrase's and forwarded sound's `compressedSha256`.
#[must_use]
pub fn compressed_sha256(packets: &[Vec<u8>]) -> String {
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    for packet in packets {
        let length = u16::try_from(packet.len()).unwrap_or(u16::MAX);
        context.update(&length.to_le_bytes());
        context.update(packet);
    }
    hex(context.finish().as_ref())
}

/// Lowercase hex of bytes.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        for nibble in [byte.wrapping_shr(4), byte & 0x0F] {
            let digit = DIGITS.get(usize::from(nibble)).copied().unwrap_or(b'0');
            out.push(char::from(digit));
        }
    }
    out
}

/// Pages written so far.
#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    sequence: u32,
}

impl Writer {
    /// Writes one page holding whole packets.
    fn page(&mut self, packets: &[Vec<u8>], granule: u64, flags: u8) {
        let mut lacing = Vec::new();
        for packet in packets {
            let mut left = packet.len();
            while left >= 255 {
                lacing.push(255);
                left = left.saturating_sub(255);
            }
            lacing.push(u8::try_from(left).unwrap_or(0));
        }
        let start = self.bytes.len();
        self.bytes.extend_from_slice(b"OggS");
        self.bytes.push(0);
        self.bytes.push(flags);
        self.bytes.extend_from_slice(&granule.to_le_bytes());
        self.bytes.extend_from_slice(&SERIAL.to_le_bytes());
        self.bytes.extend_from_slice(&self.sequence.to_le_bytes());
        self.bytes.extend_from_slice(&[0; 4]);
        self.bytes
            .push(u8::try_from(lacing.len()).unwrap_or(u8::MAX));
        self.bytes.extend_from_slice(&lacing);
        for packet in packets {
            self.bytes.extend_from_slice(packet);
        }
        let checksum = crc(self.bytes.get(start..).unwrap_or_default());
        if let Some(field) = self
            .bytes
            .get_mut(start.saturating_add(22)..start.saturating_add(26))
        {
            field.copy_from_slice(&checksum.to_le_bytes());
        }
        self.sequence = self.sequence.wrapping_add(1);
    }
}

/// Ogg's CRC-32: polynomial 0x04C11DB7, no reflection, starting at 0.
fn crc(bytes: &[u8]) -> u32 {
    let mut value: u32 = 0;
    for byte in bytes {
        value ^= u32::from(*byte).wrapping_shl(24);
        for _ in 0..8 {
            value = if value & 0x8000_0000 == 0 {
                value.wrapping_shl(1)
            } else {
                value.wrapping_shl(1) ^ 0x04C1_1DB7
            };
        }
    }
    value
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::as_conversions)]
mod tests {
    use super::*;

    /// Reads the pages back: (flags, granule, packets) of each, checking every checksum.
    fn pages(mut bytes: &[u8]) -> Vec<(u8, u64, Vec<Vec<u8>>)> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            assert_eq!(&bytes[..4], b"OggS");
            let count = usize::from(bytes[26]);
            let lacing = &bytes[27..27 + count];
            let size: usize = lacing.iter().map(|&value| usize::from(value)).sum();
            let length = 27 + count + size;
            let mut page = bytes[..length].to_vec();
            let stored = u32::from_le_bytes(page[22..26].try_into().unwrap());
            page[22..26].copy_from_slice(&[0; 4]);
            assert_eq!(crc(&page), stored);
            let granule = u64::from_le_bytes(bytes[6..14].try_into().unwrap());
            let mut packets = vec![Vec::new()];
            let mut at = 27 + count;
            for &value in lacing {
                let value = usize::from(value);
                packets
                    .last_mut()
                    .unwrap()
                    .extend_from_slice(&bytes[at..at + value]);
                at += value;
                if value < 255 {
                    packets.push(Vec::new());
                }
            }
            let _empty = packets.pop();
            out.push((bytes[5], granule, packets));
            bytes = &bytes[length..];
        }
        out
    }

    /// 120 packets of 20 ms (hybrid, one frame) crossing three pages, one 300 bytes long.
    fn sample_packets() -> Vec<Vec<u8>> {
        let mut packets: Vec<Vec<u8>> = (0..120_u8).map(|n| vec![0x78, n, n]).collect();
        packets[3] = vec![0x78; 300];
        packets
    }

    fn sample_file() -> Vec<(u8, u64, Vec<Vec<u8>>)> {
        let head = Head {
            pre_skip: 104,
            samples: 38_000,
        };
        pages(&mux(head, &sample_packets()))
    }

    // covers: REQ-SANKSHEP-011
    #[test]
    fn the_ogg_file_starts_with_the_opus_headers_and_the_pre_skip() {
        let read = sample_file();
        assert_eq!(read[0].0, FIRST_PAGE);
        assert_eq!(&read[0].2[0][..8], b"OpusHead");
        assert_eq!(
            u16::from_le_bytes([read[0].2[0][10], read[0].2[0][11]]),
            312
        );
        assert_eq!(&read[1].2[0][..8], b"OpusTags");
    }

    // covers: REQ-SANKSHEP-011
    #[test]
    fn the_ogg_file_holds_the_packets_unchanged_and_trims_the_end() {
        let read = sample_file();
        let audio: Vec<Vec<u8>> = read[2..].iter().flat_map(|page| page.2.clone()).collect();
        assert_eq!(audio, sample_packets());
        let last = read.last().unwrap();
        assert_eq!((last.0, last.1), (LAST_PAGE, 312 + 38_000 * 3));
        assert_eq!(read[2].1, 312 + 50 * 960);
    }

    // covers: REQ-SANKSHEP-011
    #[test]
    fn the_digest_is_that_of_the_packets_in_order() {
        let one = compressed_sha256(&[vec![1, 2], vec![3]]);
        assert_eq!(one.len(), 64);
        assert_ne!(one, compressed_sha256(&[vec![1], vec![2, 3]]));
    }

    // covers: REQ-SANKSHEP-011
    #[test]
    fn a_packet_lasts_what_its_table_of_contents_says() {
        let cases: [(&[u8], u64); 6] = [
            (&[0x78], 960),
            (&[0x79], 1_920),
            (&[0x0B], 0),
            (&[0x0B, 3], 2_880),
            (&[0xF8], 960),
            (&[], 0),
        ];
        for (packet, samples) in cases {
            assert_eq!(packet_samples_48k(packet), samples);
        }
    }
}
