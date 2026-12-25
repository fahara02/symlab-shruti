//! Test clips from WAV files: 16-bit PCM, one channel, and their rate changed to the one a
//! recogniser takes, in whole numbers only.

use std::fmt;

/// Lowest sample rate a clip may have, in hertz.
pub const RATE_MIN_HZ: u32 = 8_000;
/// Highest sample rate a clip may have, in hertz.
pub const RATE_MAX_HZ: u32 = 192_000;

/// The samples of one clip and their rate.
#[derive(Clone, PartialEq, Eq)]
pub struct Sound {
    /// Mono 16-bit samples.
    pub samples: Vec<i16>,
    /// Samples per second.
    pub rate_hz: u32,
}

impl Sound {
    /// How long the clip lasts, in milliseconds, rounded down.
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        let samples = u64::try_from(self.samples.len()).unwrap_or(u64::MAX);
        samples
            .saturating_mul(1_000)
            .checked_div(u64::from(self.rate_hz))
            .unwrap_or(0)
    }
}

impl fmt::Debug for Sound {
    /// Lengths only: no sample reaches a log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sound")
            .field("samples", &self.samples.len())
            .field("rate_hz", &self.rate_hz)
            .finish()
    }
}

/// Why a WAV file was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WavProblem {
    /// It does not start with a RIFF WAVE header.
    NotWave,
    /// It has no `fmt ` chunk before its `data` chunk.
    NoFormat,
    /// It has no `data` chunk.
    NoData,
    /// Its samples are not plain PCM.
    NotPcm,
    /// It has more than one channel.
    NotMono,
    /// Its samples are not 16 bits.
    NotSixteenBits,
    /// Its rate is outside [`RATE_MIN_HZ`] to [`RATE_MAX_HZ`].
    RateOutOfRange,
    /// A chunk is shorter than it says.
    Truncated,
}

impl fmt::Display for WavProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            WavProblem::NotWave => "not a RIFF WAVE file",
            WavProblem::NoFormat => "no format chunk before the data",
            WavProblem::NoData => "no data chunk",
            WavProblem::NotPcm => "not plain PCM",
            WavProblem::NotMono => "not one channel",
            WavProblem::NotSixteenBits => "not 16 bits per sample",
            WavProblem::RateOutOfRange => "sample rate out of range",
            WavProblem::Truncated => "a chunk is cut short",
        })
    }
}

impl std::error::Error for WavProblem {}

/// Reads a WAV file's bytes.
///
/// # Errors
///
/// What makes it not a 16-bit PCM mono WAV file; see [`WavProblem`].
pub fn read_wav(bytes: &[u8]) -> Result<Sound, WavProblem> {
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(WavProblem::NotWave);
    }
    let mut at = 12_usize;
    let mut rate_hz = None;
    while let Some((id, body, next)) = chunk(bytes, at)? {
        if id == b"fmt " {
            rate_hz = Some(read_format(body)?);
        }
        if id == b"data" {
            let rate_hz = rate_hz.ok_or(WavProblem::NoFormat)?;
            let samples = body
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([first(pair), pair.get(1).copied().unwrap_or(0)]))
                .collect();
            return Ok(Sound { samples, rate_hz });
        }
        at = next;
    }
    Err(WavProblem::NoData)
}

/// A chunk's id, its body, and where the next chunk starts.
type Chunk<'a> = (&'a [u8], &'a [u8], usize);

/// The chunk at `at`: its id, its body and where the next chunk starts; none past the end.
fn chunk(bytes: &[u8], at: usize) -> Result<Option<Chunk<'_>>, WavProblem> {
    let Some(header) = bytes.get(at..at.saturating_add(8)) else {
        return Ok(None);
    };
    let (id, size) = header.split_at(4);
    let size = u32::from_le_bytes(size.try_into().map_err(|_short| WavProblem::Truncated)?);
    let size = usize::try_from(size).map_err(|_large| WavProblem::Truncated)?;
    let start = at.saturating_add(8);
    let end = start.checked_add(size).ok_or(WavProblem::Truncated)?;
    let body = match bytes.get(start..end) {
        Some(body) => body,
        // A data chunk that runs to the end of the file with a size too large, as some
        // recorders write it, keeps the samples there are.
        None if id == b"data" => bytes.get(start..).unwrap_or_default(),
        None => return Err(WavProblem::Truncated),
    };
    let padding = size & 1;
    Ok(Some((id, body, end.saturating_add(padding))))
}

/// Checks a format chunk; returns the rate.
fn read_format(body: &[u8]) -> Result<u32, WavProblem> {
    let field = |from: usize, to: usize| body.get(from..to).ok_or(WavProblem::Truncated);
    let format = u16::from_le_bytes(two(field(0, 2)?));
    let channels = u16::from_le_bytes(two(field(2, 4)?));
    let rate_hz = u32::from_le_bytes(four(field(4, 8)?));
    let bits = u16::from_le_bytes(two(field(14, 16)?));
    if format != 1 {
        return Err(WavProblem::NotPcm);
    }
    if channels != 1 {
        return Err(WavProblem::NotMono);
    }
    if bits != 16 {
        return Err(WavProblem::NotSixteenBits);
    }
    if !(RATE_MIN_HZ..=RATE_MAX_HZ).contains(&rate_hz) {
        return Err(WavProblem::RateOutOfRange);
    }
    Ok(rate_hz)
}

/// Changes a clip's rate by straight lines between neighbouring samples, in whole numbers.
///
/// There is no low-pass filter: going down, sound above the new rate's half folds back into
/// the clip. Test clips should be recorded at the recogniser's rate or above it by a whole
/// factor; see `docs/bench.md`.
///
/// ```
/// use shruti_bench::wav::{Sound, resample};
/// let sound = Sound { samples: vec![0, 100, 200, 300], rate_hz: 8_000 };
/// let up = resample(&sound, 16_000);
/// assert_eq!(up.samples, vec![0, 50, 100, 150, 200, 250, 300, 300]);
/// ```
#[must_use]
pub fn resample(sound: &Sound, rate_hz: u32) -> Sound {
    if sound.rate_hz == rate_hz || rate_hz == 0 {
        return sound.clone();
    }
    let (from, to) = (u64::from(sound.rate_hz), u64::from(rate_hz));
    let length = u64::try_from(sound.samples.len()).unwrap_or(u64::MAX);
    let wanted = length.saturating_mul(to).checked_div(from).unwrap_or(0);
    let samples = (0..wanted)
        .map(|index| between(&sound.samples, index.saturating_mul(from), to))
        .collect();
    Sound { samples, rate_hz }
}

/// The sample at `position / to` source samples, on the line between its two neighbours.
fn between(samples: &[i16], position: u64, to: u64) -> i16 {
    let index = position.checked_div(to).unwrap_or(0);
    let fraction = position.checked_rem(to).unwrap_or(0);
    let at = |index: u64| {
        usize::try_from(index)
            .ok()
            .and_then(|index| samples.get(index).copied())
    };
    let Some(before) = at(index) else {
        return 0;
    };
    let after = at(index.saturating_add(1)).unwrap_or(before);
    let rise = i64::from(after).saturating_sub(i64::from(before));
    let fraction = i64::try_from(fraction).unwrap_or(0);
    let to = i64::try_from(to).unwrap_or(1);
    let step = rise.saturating_mul(fraction).checked_div(to).unwrap_or(0);
    i16::try_from(i64::from(before).saturating_add(step)).unwrap_or(before)
}

/// The first byte, or 0.
fn first(bytes: &[u8]) -> u8 {
    bytes.first().copied().unwrap_or(0)
}

/// Two bytes as an array; zeros when short.
fn two(bytes: &[u8]) -> [u8; 2] {
    bytes.try_into().unwrap_or([0; 2])
}

/// Four bytes as an array; zeros when short.
fn four(bytes: &[u8]) -> [u8; 4] {
    bytes.try_into().unwrap_or([0; 4])
}

/// A 16-bit PCM mono WAV file holding these samples, as the tests and the documentation write
/// one.
#[must_use]
pub fn write_wav(sound: &Sound) -> Vec<u8> {
    let data_bytes = u32::try_from(sound.samples.len().saturating_mul(2)).unwrap_or(u32::MAX);
    let byte_rate = sound.rate_hz.saturating_mul(2);
    let mut bytes = Vec::with_capacity(sound.samples.len().saturating_mul(2).saturating_add(44));
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&data_bytes.saturating_add(36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&sound.rate_hz.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in &sound.samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn sound(samples: Vec<i16>, rate_hz: u32) -> Sound {
        Sound { samples, rate_hz }
    }

    // covers: REQ-BENCH-001
    #[test]
    fn a_written_file_reads_back_the_same() {
        let original = sound(vec![0, -1, 32_767, -32_768, 5], 16_000);
        assert_eq!(read_wav(&write_wav(&original)), Ok(original));
    }

    // covers: REQ-BENCH-001
    #[test]
    fn stereo_float_and_odd_rates_are_refused() {
        let mut bytes = write_wav(&sound(vec![1, 2], 16_000));
        bytes[22] = 2;
        assert_eq!(read_wav(&bytes), Err(WavProblem::NotMono));
        let mut bytes = write_wav(&sound(vec![1, 2], 16_000));
        bytes[20] = 3;
        assert_eq!(read_wav(&bytes), Err(WavProblem::NotPcm));
        let mut bytes = write_wav(&sound(vec![1, 2], 16_000));
        bytes[34] = 8;
        assert_eq!(read_wav(&bytes), Err(WavProblem::NotSixteenBits));
        assert_eq!(
            read_wav(&write_wav(&sound(vec![1], 4_000))),
            Err(WavProblem::RateOutOfRange)
        );
        assert_eq!(
            read_wav(b"not a wave file at all"),
            Err(WavProblem::NotWave)
        );
    }

    // covers: REQ-BENCH-001
    #[test]
    fn cut_files_are_refused_without_panic() {
        let bytes = write_wav(&sound(vec![1, 2, 3, 4], 16_000));
        for end in 0..bytes.len() {
            let _either = read_wav(&bytes[..end]);
        }
        assert_eq!(read_wav(&bytes[..30]), Err(WavProblem::Truncated));
        assert_eq!(read_wav(&bytes[..36]), Err(WavProblem::NoData));
    }

    // covers: REQ-BENCH-001
    #[test]
    fn going_down_by_a_whole_factor_keeps_every_other_sample() {
        let down = resample(&sound(vec![0, 10, 20, 30, 40, 50], 32_000), 16_000);
        assert_eq!(down.samples, vec![0, 20, 40]);
        assert_eq!(down.rate_hz, 16_000);
    }

    // covers: REQ-BENCH-001
    #[test]
    fn an_uneven_ratio_keeps_the_length_and_the_extremes_in_range() {
        let samples: Vec<i16> = (0..441)
            .map(|i| if i % 2 == 0 { i16::MAX } else { i16::MIN })
            .collect();
        let down = resample(&sound(samples, 44_100), 16_000);
        assert_eq!(down.samples.len(), 160);
        assert_eq!(down.duration_ms(), 10);
        let same = resample(&sound(vec![1, 2], 16_000), 16_000);
        assert_eq!(same.samples, vec![1, 2]);
    }

    #[test]
    fn a_sound_shows_no_sample() {
        let shown = format!("{:?}", sound(vec![12_345; 3], 16_000));
        assert!(!shown.contains("12345"));
        assert!(shown.contains("samples: 3"));
    }
}
