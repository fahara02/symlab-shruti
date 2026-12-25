//! The canonical encoding: one byte form for every event, the same on every system, so that two
//! runs can be compared byte for byte (guarantee 13) and a journal can hold them later.
//!
//! Form: unsigned whole numbers as LEB128, signed ones zig-zagged first, text and lists with
//! their length first, enums with a tag byte. Every encoding starts with `ENCODING_VERSION`.

/// The version of the byte form. It changes whenever one encoded value would read differently.
/// Version 6 adds a language's near-heading limit and written marks; version 5 still reads.
pub const ENCODING_VERSION: u32 = 6;

/// The oldest version still read. What a newer version added reads as it was before it: off.
pub(crate) const ENCODING_VERSION_OLDEST: u32 = 5;

/// Collects the bytes of values written into it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Encoder {
    bytes: Vec<u8>,
}

/// A value with one canonical byte form.
pub trait Encode {
    /// Writes this value's bytes.
    fn encode(&self, out: &mut Encoder);
}

/// Bits of a number written per LEB128 byte.
const LEB_BITS: u32 = 7;
/// The marker of "more bytes follow" in LEB128.
const LEB_MORE: u8 = 0x80;
/// The payload bits of one LEB128 byte.
const LEB_PAYLOAD: u64 = 0x7f;

impl Encoder {
    /// A new encoder whose bytes start with the encoding version.
    #[must_use]
    pub fn new() -> Encoder {
        let mut out = Encoder { bytes: Vec::new() };
        out.u64(u64::from(ENCODING_VERSION));
        out
    }

    /// The bytes written so far.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Writes an unsigned number.
    pub fn u64(&mut self, value: u64) {
        let mut rest = value;
        for _ in 0..=(u64::BITS / LEB_BITS) {
            let low = u8::try_from(rest & LEB_PAYLOAD).unwrap_or(0);
            rest >>= LEB_BITS;
            if rest == 0 {
                self.bytes.push(low);
                return;
            }
            self.bytes.push(low | LEB_MORE);
        }
    }

    /// Writes a signed number, zig-zagged so that small negative numbers stay short.
    pub fn i64(&mut self, value: i64) {
        let zigzag = (value << 1) ^ (value >> (i64::BITS - 1));
        self.u64(u64::from_ne_bytes(zigzag.to_ne_bytes()));
    }

    /// Writes a tag byte of an enum variant.
    pub fn tag(&mut self, tag: u8) {
        self.bytes.push(tag);
    }

    /// Writes a truth value.
    pub fn bool(&mut self, value: bool) {
        self.bytes.push(u8::from(value));
    }

    /// Writes text: its byte length, then its UTF-8 bytes.
    pub fn text(&mut self, value: &str) {
        self.u64(u64::try_from(value.len()).unwrap_or(u64::MAX));
        self.bytes.extend_from_slice(value.as_bytes());
    }

    /// Writes a list: its length, then each element.
    pub fn list<T: Encode>(&mut self, values: &[T]) {
        self.u64(u64::try_from(values.len()).unwrap_or(u64::MAX));
        for value in values {
            value.encode(self);
        }
    }

    /// Writes an optional value: a tag 0 for none, 1 and the value for some.
    pub fn option<T: Encode>(&mut self, value: Option<&T>) {
        match value {
            None => self.tag(0),
            Some(inner) => {
                self.tag(1);
                inner.encode(self);
            }
        }
    }

    /// A 64-bit FNV-1a digest of the bytes, to compare long runs cheaply.
    #[must_use]
    pub fn digest(&self) -> u64 {
        fnv1a(&self.bytes)
    }
}

impl std::fmt::Debug for Encoder {
    /// The length only: encoded events hold heard words (guarantee 12).
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Encoder({} bytes)", self.bytes.len())
    }
}

/// FNV-1a's offset basis for 64 bits.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a's prime for 64 bits.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The FNV-1a digest of `bytes`.
#[must_use]
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

#[cfg(test)]
mod tests {
    use super::Encoder;

    // covers: REQ-SAME-002
    #[test]
    fn numbers_have_one_short_form() {
        let mut out = Encoder::new();
        out.u64(0);
        out.u64(127);
        out.u64(128);
        out.i64(-1);
        assert_eq!(out.bytes(), &[6, 0, 127, 0x80, 1, 1]);
    }

    #[test]
    fn the_largest_number_fits() {
        let mut out = Encoder::new();
        out.u64(u64::MAX);
        assert_eq!(out.bytes().len(), 11);
    }
}
