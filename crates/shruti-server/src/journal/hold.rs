//! The hub's own records in a dictation's journal, beside the records of events: a hold for a
//! replaced speaker and its end. A hold is the core's work in hand (`Command::Reserve` is kept
//! over no rebuild), so the hub writes it itself; a new hub reads it back and holds the same parts
//! again until the same moment on its clock, for the same speaker's lease.
//!
//! A hub record starts, after its moment, with the byte 0, which no record of events starts with
//! (the core's encoding never had a version 0); then, in the core's canonical encoding, its
//! version and the hub record's own version, its kind and its fields. A journal written before
//! has no such record and reads as it did; a hub older than this one refuses a journal that holds
//! one, as a record of another version.

use shruti_core::{DecodeError, Decoder, Encoder, PartNo, SampleOffset, TimeMs};

/// The byte after the moment that makes a record the hub's own.
pub(crate) const HUB_MARK: u8 = 0;
/// The version of the hub's records.
const HUB_VERSION: u64 = 1;
/// The kind of a hold.
const HELD_TAG: u8 = 1;
/// The kind of a hold's end.
const RELEASED_TAG: u8 = 2;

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

/// One record of the hub's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HubRecord {
    /// Parts were held.
    Held(Hold),
    /// The hold that began at this part ended before its time: the speaker came back and left.
    Released {
        /// The first part of the hold.
        first: PartNo,
    },
}

impl HubRecord {
    /// The record's bytes: the moment as 8 bytes, least significant first, the mark, then the
    /// encoding's version, the hub record's version, the kind and its fields.
    pub(crate) fn encode(&self, written_at: TimeMs) -> Vec<u8> {
        let mut out = Encoder::new();
        out.u64(HUB_VERSION);
        match self {
            HubRecord::Held(hold) => {
                out.tag(HELD_TAG);
                out.option(hold.lease.as_ref());
                out.u64(u64::from(hold.first.0));
                out.u64(u64::from(hold.last.0));
                out.u64(hold.end.0);
                out.u64(hold.until.0);
                out.u64(hold.leases);
            }
            HubRecord::Released { first } => {
                out.tag(RELEASED_TAG);
                out.u64(u64::from(first.0));
            }
        }
        let mut bytes = written_at.0.to_le_bytes().to_vec();
        bytes.push(HUB_MARK);
        bytes.extend_from_slice(out.bytes());
        bytes
    }

    /// Reads the bytes after a record's moment that start with the mark, strictly.
    pub(crate) fn decode(bytes: &[u8]) -> Result<HubRecord, DecodeError> {
        let Some((&HUB_MARK, rest)) = bytes.split_first() else {
            return Err(DecodeError::BadTag { at: 0 });
        };
        let mut input = Decoder::new(rest);
        input.version()?;
        let found = input.u64()?;
        if found != HUB_VERSION {
            return Err(DecodeError::UnknownVersion { found });
        }
        let at = input.position();
        let record = match input.tag()? {
            HELD_TAG => HubRecord::Held(read_hold(&mut input)?),
            RELEASED_TAG => HubRecord::Released {
                first: PartNo(input.narrow()?),
            },
            _ => return Err(DecodeError::BadTag { at }),
        };
        input.finish()?;
        Ok(record)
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
    use crate::journal::Record;

    fn hold() -> HubRecord {
        HubRecord::Held(Hold {
            lease: Some("d1.1".to_owned()),
            first: PartNo(1),
            last: PartNo(3),
            end: SampleOffset(64_000),
            until: TimeMs(61_000),
            leases: 2,
        })
    }

    // covers: REQ-SERVER-037
    #[test]
    fn a_hold_reads_back_and_is_never_taken_for_events() {
        for record in [hold(), HubRecord::Released { first: PartNo(1) }] {
            let bytes = record.encode(TimeMs(1_234));
            let rest = bytes.get(8..).unwrap_or_default();
            assert_eq!(HubRecord::decode(rest), Ok(record));
            assert!(
                Record::decode(&bytes).is_err(),
                "an older reader refuses it"
            );
            assert!(
                HubRecord::decode(rest.get(..rest.len().saturating_sub(1)).unwrap_or_default())
                    .is_err()
            );
            let mut longer = rest.to_vec();
            longer.push(0);
            assert!(HubRecord::decode(&longer).is_err());
        }
        let mut other = hold().encode(TimeMs(0));
        if let Some(version) = other.get_mut(10) {
            *version = 2;
        }
        let rest = other.get(8..).unwrap_or_default();
        assert_eq!(
            HubRecord::decode(rest),
            Err(DecodeError::UnknownVersion { found: 2 })
        );
    }
}
