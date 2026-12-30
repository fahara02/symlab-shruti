//! The hub's hold for a replaced speaker, as it is kept beside a dictation's journal
//! (`Journal::keep_hold`), never in it. A hold is the core's work in hand (`Command::Reserve` is
//! kept over no rebuild), so the hub keeps it itself; a new hub reads it back and holds the same
//! parts again until the same moment on its clock, for the same speaker's lease. The journal's
//! records stay as they were, so a hub older than this one reads them as it always did; it only
//! loses the hold.
//!
//! The bytes: the byte 0, then in the core's canonical encoding the encoding's version, the hold's
//! own version (1), the kind (1, a hold) and its fields. Read strictly: anything else is refused.

use shruti_core::{DecodeError, Decoder, Encoder, PartNo, SampleOffset, TimeMs};

/// The first byte of a hold.
const HOLD_MARK: u8 = 0;
/// The version of a hold's bytes.
const HOLD_VERSION: u64 = 1;
/// The kind of a hold.
const HELD_TAG: u8 = 1;

/// Parts held for a replaced speaker, as the hub held them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hold {
    /// The replaced speaker's lease: it comes back with it.
    pub(crate) lease: Option<String>,
    /// The first part held.
    pub(crate) first: PartNo,
    /// The last part held.
    pub(crate) last: PartNo,
    /// The sample after the held sound.
    pub(crate) end: SampleOffset,
    /// When the hold ends, on the hub's clock.
    pub(crate) until: TimeMs,
    /// Leases the room had given, with the one of the speaker welcomed after the hold: a new
    /// hub numbers its leases after them, so no later speaker gets the held one.
    pub(crate) leases: u64,
}

impl Hold {
    /// The hold's bytes.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Encoder::new();
        out.u64(HOLD_VERSION);
        out.tag(HELD_TAG);
        out.option(self.lease.as_ref());
        out.u64(u64::from(self.first.0));
        out.u64(u64::from(self.last.0));
        out.u64(self.end.0);
        out.u64(self.until.0);
        out.u64(self.leases);
        let mut bytes = vec![HOLD_MARK];
        bytes.extend_from_slice(out.bytes());
        bytes
    }

    /// Reads a hold, strictly.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Hold, DecodeError> {
        let Some((&HOLD_MARK, rest)) = bytes.split_first() else {
            return Err(DecodeError::BadTag { at: 0 });
        };
        let mut input = Decoder::new(rest);
        input.version()?;
        let found = input.u64()?;
        if found != HOLD_VERSION {
            return Err(DecodeError::UnknownVersion { found });
        }
        let at = input.position();
        if input.tag()? != HELD_TAG {
            return Err(DecodeError::BadTag { at });
        }
        let hold = read_hold(&mut input)?;
        input.finish()?;
        Ok(hold)
    }
}

/// Reads the fields of a hold.
fn read_hold(input: &mut Decoder<'_>) -> Result<Hold, DecodeError> {
    Ok(Hold {
        lease: input.option()?,
        first: PartNo(input.narrow()?),
        last: PartNo(input.narrow()?),
        end: SampleOffset(input.u64()?),
        until: TimeMs(input.u64()?),
        leases: input.u64()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold() -> Hold {
        Hold {
            lease: Some("d1.1".to_owned()),
            first: PartNo(1),
            last: PartNo(3),
            end: SampleOffset(64_000),
            until: TimeMs(61_000),
            leases: 2,
        }
    }

    // covers: REQ-SERVER-037
    #[test]
    fn a_hold_reads_back_and_nothing_else_does() {
        let bytes = hold().encode();
        assert_eq!(Hold::decode(&bytes), Ok(hold()));
        let short = bytes
            .get(..bytes.len().saturating_sub(1))
            .unwrap_or_default();
        assert!(Hold::decode(short).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Hold::decode(&longer).is_err());
        let mut other = bytes;
        if let Some(version) = other.get_mut(2) {
            *version = 2;
        }
        assert_eq!(
            Hold::decode(&other),
            Err(DecodeError::UnknownVersion { found: 2 })
        );
    }
}
