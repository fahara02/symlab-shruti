//! Sound as the native runtimes take it: 32-bit floats from -1 to 1. The only floating-point
//! arithmetic of the crate is here, at the edge where a runtime needs it.

/// The scale of 16-bit samples: `i16::MIN` becomes exactly -1.
const SCALE: f32 = 32_768.0;

/// Samples as floats from -1 to 1.
#[must_use]
// DEV-002: the runtimes take floating-point samples; dividing by a power of two is exact.
#[expect(clippy::float_arithmetic)]
pub fn to_float(pcm: &[i16]) -> Vec<f32> {
    pcm.iter()
        .map(|sample| f32::from(*sample) / SCALE)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::to_float;

    #[test]
    fn the_ends_are_minus_one_and_almost_one() {
        let floats = to_float(&[i16::MIN, 0, i16::MAX]);
        assert_eq!(floats[0], -1.0);
        assert_eq!(floats[1], 0.0);
        assert!(floats[2] < 1.0 && floats[2] > 0.999);
    }
}
