//! Reading the canonical encoding back, strictly: every byte string reads as at most one value,
//! and only the bytes the writer would have written for it are taken. A short, damaged or
//! non-canonical input is a typed error, never a panic, and nothing is allocated for more than
//! the bytes that are there.

use std::fmt;

use crate::encoding::writer::{ENCODING_VERSION, ENCODING_VERSION_OLDEST};

/// Why bytes could not be read as the canonical encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The bytes end before the value does.
    Truncated,
    /// A number is written with more bytes than it needs, or is too large for 64 bits.
    Overlong {
        /// The byte where the number starts.
        at: u64,
    },
    /// A tag, truth value or option marker that no value has.
    BadTag {
        /// The byte of the tag.
        at: u64,
    },
    /// Text that is not UTF-8.
    BadText {
        /// The byte where the text's length starts.
        at: u64,
    },
    /// A number too large for its unit, such as a permille above 1000.
    BadNumber {
        /// The byte where the number starts.
        at: u64,
    },
    /// A set or map whose entries are not in strictly increasing order: the writer writes each
    /// entry once, in order.
    NotCanonical {
        /// The byte where the entry starts.
        at: u64,
    },
    /// The encoding's version is neither `ENCODING_VERSION` nor an older one still read.
    UnknownVersion {
        /// The version found.
        found: u64,
    },
    /// Bytes follow the value.
    TrailingBytes {
        /// The first byte that follows.
        at: u64,
    },
    /// Settings that do not pass the settings check.
    BadSettings {
        /// The byte where the settings start.
        at: u64,
    },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Truncated => write!(formatter, "the bytes end too early"),
            DecodeError::Overlong { at } => {
                write!(formatter, "number not in its short form at {at}")
            }
            DecodeError::BadTag { at } => write!(formatter, "unknown tag at {at}"),
            DecodeError::BadText { at } => write!(formatter, "text not UTF-8 at {at}"),
            DecodeError::BadNumber { at } => write!(formatter, "number out of range at {at}"),
            DecodeError::NotCanonical { at } => write!(formatter, "entry out of order at {at}"),
            DecodeError::UnknownVersion { found } => write!(formatter, "unknown version {found}"),
            DecodeError::TrailingBytes { at } => write!(formatter, "bytes follow at {at}"),
            DecodeError::BadSettings { at } => write!(formatter, "settings fail the check at {at}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// A value that can be read back from its canonical byte form; the inverse of `Encode`.
pub trait Decode: Sized {
    /// Reads one value.
    ///
    /// # Errors
    /// When the bytes are not the canonical form of a value of this type.
    fn decode(input: &mut Decoder<'_>) -> Result<Self, DecodeError>;
}

/// Reads values from bytes, front to back. Every read is checked against the bytes left.
#[derive(Clone)]
pub struct Decoder<'bytes> {
    bytes: &'bytes [u8],
    position: usize,
    version: u32,
}

/// Bits of a number read per LEB128 byte.
const LEB_BITS: u32 = 7;
/// The marker of "more bytes follow" in LEB128.
const LEB_MORE: u8 = 0x80;
/// The payload bits of one LEB128 byte.
const LEB_PAYLOAD: u8 = 0x7f;
/// The most bytes a 64-bit number takes.
const LEB_BYTES_MAX: u32 = 10;
/// The largest last byte of a ten-byte number: only bit 63 is left for it.
const LEB_LAST_MAX: u8 = 1;

impl<'bytes> Decoder<'bytes> {
    /// A reader at the first byte. The version is not read: see `version`. Until it is, the
    /// bytes are read as `ENCODING_VERSION` writes them.
    #[must_use]
    pub fn new(bytes: &'bytes [u8]) -> Decoder<'bytes> {
        Decoder {
            bytes,
            position: 0,
            version: ENCODING_VERSION,
        }
    }

    /// The version the bytes are read as: the one `version` read, else `ENCODING_VERSION`.
    pub(crate) fn version_read(&self) -> u32 {
        self.version
    }

    /// The position of the next byte to read.
    #[must_use]
    pub fn position(&self) -> u64 {
        u64::try_from(self.position).unwrap_or(u64::MAX)
    }

    /// The number of bytes not yet read.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.position)
    }

    /// Reads the version and refuses any but `ENCODING_VERSION` and the older ones still read
    /// (from version 5); what follows is read as that version wrote it.
    ///
    /// # Errors
    /// `UnknownVersion`, or the errors of `u64`.
    pub fn version(&mut self) -> Result<(), DecodeError> {
        let found = self.u64()?;
        let known = u64::from(ENCODING_VERSION_OLDEST)..=u64::from(ENCODING_VERSION);
        match u32::try_from(found) {
            Ok(version) if known.contains(&found) => {
                self.version = version;
                Ok(())
            }
            Ok(_) | Err(_) => Err(DecodeError::UnknownVersion { found }),
        }
    }

    /// Refuses bytes after the last value.
    ///
    /// # Errors
    /// `TrailingBytes` when any byte is left.
    pub fn finish(&self) -> Result<(), DecodeError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            let at = self.position();
            Err(DecodeError::TrailingBytes { at })
        }
    }

    /// Reads one byte.
    fn byte(&mut self) -> Result<u8, DecodeError> {
        let byte = self
            .bytes
            .get(self.position)
            .copied()
            .ok_or(DecodeError::Truncated)?;
        self.position = self.position.saturating_add(1);
        Ok(byte)
    }

    /// Reads an unsigned number in its one short LEB128 form.
    ///
    /// # Errors
    /// `Truncated`, or `Overlong` for a longer form than needed or a number past 64 bits.
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        let at = self.position();
        let mut value: u64 = 0;
        let mut shift: u32 = 0;
        for index in 0..LEB_BYTES_MAX {
            let byte = self.byte()?;
            let last = index.saturating_add(1) == LEB_BYTES_MAX;
            if last && byte > LEB_LAST_MAX {
                return Err(DecodeError::Overlong { at });
            }
            let payload = u64::from(byte & LEB_PAYLOAD);
            value |= payload.checked_shl(shift).unwrap_or(0);
            if byte & LEB_MORE == 0 {
                if byte == 0 && index > 0 {
                    return Err(DecodeError::Overlong { at });
                }
                return Ok(value);
            }
            shift = shift.saturating_add(LEB_BITS);
        }
        Err(DecodeError::Overlong { at })
    }

    /// Reads a zig-zagged signed number.
    ///
    /// # Errors
    /// The errors of `u64`.
    pub fn i64(&mut self) -> Result<i64, DecodeError> {
        let zigzag = self.u64()?;
        let half = i64::from_ne_bytes((zigzag >> 1).to_ne_bytes());
        let sign = if zigzag & 1 == 1 { -1 } else { 0 };
        Ok(half ^ sign)
    }

    /// Reads a number that must fit a narrower unit, such as a part number.
    ///
    /// # Errors
    /// `BadNumber` when it does not fit, or the errors of `u64`.
    pub fn narrow<T: TryFrom<u64>>(&mut self) -> Result<T, DecodeError> {
        let at = self.position();
        let value = self.u64()?;
        T::try_from(value).map_err(|_| DecodeError::BadNumber { at })
    }

    /// Reads a tag byte; the caller refuses tags it does not know, with `BadTag` at the tag's
    /// position (read `position` first).
    ///
    /// # Errors
    /// `Truncated`.
    pub fn tag(&mut self) -> Result<u8, DecodeError> {
        self.byte()
    }

    /// Reads a truth value: 0 or 1.
    ///
    /// # Errors
    /// `Truncated`, or `BadTag` for any other byte.
    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        let at = self.position();
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError::BadTag { at }),
        }
    }

    /// Reads a length that counts bytes or values still to come: each takes at least a byte,
    /// so a length past the bytes left is cut off.
    fn length(&mut self) -> Result<usize, DecodeError> {
        let length = self.u64()?;
        match usize::try_from(length) {
            Ok(length) if length <= self.remaining() => Ok(length),
            Ok(_) | Err(_) => Err(DecodeError::Truncated),
        }
    }

    /// Reads text: its byte length, then UTF-8 bytes.
    ///
    /// # Errors
    /// `Truncated`, `BadText`, or the errors of `u64`.
    pub fn text(&mut self) -> Result<String, DecodeError> {
        let at = self.position();
        let length = self.length()?;
        let end = self.position.saturating_add(length);
        let bytes = self
            .bytes
            .get(self.position..end)
            .ok_or(DecodeError::Truncated)?;
        let text = std::str::from_utf8(bytes).map_err(|_| DecodeError::BadText { at })?;
        self.position = end;
        Ok(text.to_owned())
    }

    /// Reads a list: its length, then each element read by `read`.
    ///
    /// # Errors
    /// `Truncated` for a length past the bytes left, or the errors of `read`.
    pub fn list_with<T>(
        &mut self,
        mut read: impl FnMut(&mut Decoder<'bytes>) -> Result<T, DecodeError>,
    ) -> Result<Vec<T>, DecodeError> {
        let length = self.length()?;
        let mut values = Vec::new();
        for _ in 0..length {
            values.push(read(self)?);
        }
        Ok(values)
    }

    /// Reads a list of values.
    ///
    /// # Errors
    /// As `list_with`.
    pub fn list<T: Decode>(&mut self) -> Result<Vec<T>, DecodeError> {
        self.list_with(T::decode)
    }

    /// Reads a list written from a set: strictly increasing, each element once.
    ///
    /// # Errors
    /// `NotCanonical` for an element not above the one before, or as `list_with`.
    pub fn ordered_list<T: Decode + Ord>(&mut self) -> Result<Vec<T>, DecodeError> {
        let pairs = self.ordered_pairs_with(|input| Ok((T::decode(input)?, ())))?;
        Ok(pairs.into_iter().map(|(value, ())| value).collect())
    }

    /// Reads a list of keys and values written from a map: keys strictly increasing.
    ///
    /// # Errors
    /// `NotCanonical` for a key not above the one before, or as `list_with`.
    pub fn ordered_pairs<K: Decode + Ord, V: Decode>(
        &mut self,
    ) -> Result<Vec<(K, V)>, DecodeError> {
        self.ordered_pairs_with(|input| Ok((K::decode(input)?, V::decode(input)?)))
    }

    /// Reads pairs with `read`, refusing a key not above the key before.
    fn ordered_pairs_with<K: Ord, V>(
        &mut self,
        mut read: impl FnMut(&mut Decoder<'bytes>) -> Result<(K, V), DecodeError>,
    ) -> Result<Vec<(K, V)>, DecodeError> {
        self.list_with(|input| {
            let at = input.position();
            read(input).map(|pair| (at, pair))
        })
        .and_then(|entries| {
            let mut pairs: Vec<(K, V)> = Vec::new();
            for (at, (key, value)) in entries {
                if pairs.last().is_some_and(|(before, _)| *before >= key) {
                    return Err(DecodeError::NotCanonical { at });
                }
                pairs.push((key, value));
            }
            Ok(pairs)
        })
    }

    /// Reads an optional value: tag 0 for none, 1 and the value for some.
    ///
    /// # Errors
    /// `BadTag` for any other tag, or the errors of the value.
    pub fn option<T: Decode>(&mut self) -> Result<Option<T>, DecodeError> {
        let at = self.position();
        match self.tag()? {
            0 => Ok(None),
            1 => T::decode(self).map(Some),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl fmt::Debug for Decoder<'_> {
    /// The position and length only: encoded events hold heard words (guarantee 12).
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Decoder({} of {} bytes)",
            self.position,
            self.bytes.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{DecodeError, Decoder};
    use crate::encoding::writer::Encoder;

    fn number(bytes: &[u8]) -> Result<u64, DecodeError> {
        Decoder::new(bytes).u64()
    }

    // covers: REQ-SAME-005
    #[test]
    fn numbers_read_back_in_their_one_short_form() {
        for value in [
            0,
            1,
            127,
            128,
            300,
            u64::from(u32::MAX),
            u64::MAX - 1,
            u64::MAX,
        ] {
            let mut out = Encoder::new();
            out.u64(value);
            let mut input = Decoder::new(out.bytes());
            input.version().unwrap();
            assert_eq!(input.u64(), Ok(value));
            assert_eq!(input.finish(), Ok(()));
        }
        for value in [0, 1, -1, 63, -64, i64::MIN, i64::MAX] {
            let mut out = Encoder::new();
            out.i64(value);
            let mut input = Decoder::new(out.bytes());
            input.version().unwrap();
            assert_eq!(input.i64(), Ok(value));
        }
    }

    // covers: REQ-SAME-005
    #[test]
    fn longer_forms_and_cut_numbers_are_refused() {
        assert_eq!(number(&[0x80, 0x00]), Err(DecodeError::Overlong { at: 0 }));
        assert_eq!(
            number(&[0x81, 0x80, 0x00]),
            Err(DecodeError::Overlong { at: 0 })
        );
        let mut eleven = vec![0xff; 10];
        eleven.push(0x01);
        assert_eq!(number(&eleven), Err(DecodeError::Overlong { at: 0 }));
        let mut past = vec![0xff; 9];
        past.push(0x02);
        assert_eq!(number(&past), Err(DecodeError::Overlong { at: 0 }));
        assert_eq!(number(&[]), Err(DecodeError::Truncated));
        assert_eq!(number(&[0x80]), Err(DecodeError::Truncated));
        assert_eq!(
            Decoder::new(&[2]).version(),
            Err(DecodeError::UnknownVersion { found: 2 })
        );
    }

    // covers: REQ-SAME-005
    #[test]
    fn text_truth_and_lengths_are_checked() {
        assert_eq!(Decoder::new(&[2, b'a', b'b']).text().as_deref(), Ok("ab"));
        assert_eq!(
            Decoder::new(&[3, b'a', b'b']).text(),
            Err(DecodeError::Truncated)
        );
        assert_eq!(
            Decoder::new(&[1, 0xff]).text(),
            Err(DecodeError::BadText { at: 0 })
        );
        assert_eq!(
            Decoder::new(&[2]).bool(),
            Err(DecodeError::BadTag { at: 0 })
        );
    }

    // covers: REQ-SAME-005
    #[test]
    fn lists_orders_and_ranges_are_checked() {
        let huge = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert_eq!(
            Decoder::new(&huge).list::<u64>(),
            Err(DecodeError::Truncated)
        );
        assert_eq!(
            Decoder::new(&[2, 5, 5]).ordered_list::<u64>(),
            Err(DecodeError::NotCanonical { at: 2 })
        );
        assert_eq!(
            Decoder::new(&[0x80, 0x02]).narrow::<u8>(),
            Err(DecodeError::BadNumber { at: 0 })
        );
        assert_eq!(
            Decoder::new(&[0]).finish(),
            Err(DecodeError::TrailingBytes { at: 0 })
        );
    }
}
