//! What the hub keeps beside a dictation's journal besides a hold (`Journal::keep_beside`): the
//! dictation's details given at open, and the host's ack. A new hub reads them back after a
//! restart, so a rebuilt dictation keeps its owner, profile and the host's notes (a label, a
//! trace, the grants given since), and the host's pull goes on after its last ack. The journal's
//! records stay as they were, so a hub older than this one reads them as it always did; it only
//! loses what is kept beside them.
//!
//! The bytes of each: the byte 0, then in the core's canonical encoding the encoding's version,
//! the kind's own version (1), the kind (2, details; 3, an ack) and its fields. Details: the owner
//! and the profile (each optional text), then the notes as a list of key and value texts, keys
//! strictly increasing. An ack: the last event the host acked. Read strictly: anything else is
//! refused, and a hub that refuses them keeps the journal and only loses them.

use std::collections::BTreeMap;

use shruti_core::{DecodeError, Decoder, Encoder, Seq};

/// The first byte of what is kept beside a journal.
const MARK: u8 = 0;
/// The version of their bytes.
const VERSION: u64 = 1;
/// The kind of details.
const DETAILS_TAG: u8 = 2;
/// The kind of an ack.
const ACKED_TAG: u8 = 3;

/// A dictation's details: given when it opened, and the host's notes since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Details {
    /// The name its limits count against (`Caller::accountable`).
    pub(crate) owner: Option<String>,
    /// The profile it was opened from.
    pub(crate) profile: Option<String>,
    /// The host's notes, by key.
    pub(crate) notes: BTreeMap<String, String>,
}

impl Details {
    /// The details of a dictation opened now for `owner` from `profile`, with the host's notes.
    pub(crate) fn opened(owner: &str, profile: &str, notes: BTreeMap<String, String>) -> Details {
        Details {
            owner: Some(owner.to_owned()),
            profile: Some(profile.to_owned()),
            notes,
        }
    }

    /// The details' bytes.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = head(DETAILS_TAG);
        out.option(self.owner.as_ref());
        out.option(self.profile.as_ref());
        out.u64(u64::try_from(self.notes.len()).unwrap_or(u64::MAX));
        for (key, value) in &self.notes {
            out.text(key);
            out.text(value);
        }
        framed(&out)
    }

    /// Reads details, strictly.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Details, DecodeError> {
        read(bytes, DETAILS_TAG, |input| {
            let owner = input.option()?;
            let profile = input.option()?;
            let notes = input.ordered_pairs::<String, String>()?;
            Ok(Details {
                owner,
                profile,
                notes: notes.into_iter().collect(),
            })
        })
    }
}

/// The bytes of the host's ack.
pub(crate) fn encode_acked(acked: Seq) -> Vec<u8> {
    let mut out = head(ACKED_TAG);
    out.u64(acked.0);
    framed(&out)
}

/// Reads the host's ack, strictly.
pub(crate) fn decode_acked(bytes: &[u8]) -> Result<Seq, DecodeError> {
    read(bytes, ACKED_TAG, |input| Ok(Seq(input.u64()?)))
}

/// An encoder with the own version and the kind written.
fn head(tag: u8) -> Encoder {
    let mut out = Encoder::new();
    out.u64(VERSION);
    out.tag(tag);
    out
}

/// The mark, then the encoder's bytes.
fn framed(out: &Encoder) -> Vec<u8> {
    let mut bytes = vec![MARK];
    bytes.extend_from_slice(out.bytes());
    bytes
}

/// Reads one kind strictly: the mark, the versions, the kind, its fields and nothing after.
fn read<T>(
    bytes: &[u8],
    tag: u8,
    fields: impl FnOnce(&mut Decoder<'_>) -> Result<T, DecodeError>,
) -> Result<T, DecodeError> {
    let Some((&MARK, rest)) = bytes.split_first() else {
        return Err(DecodeError::BadTag { at: 0 });
    };
    let mut input = Decoder::new(rest);
    input.version()?;
    let found = input.u64()?;
    if found != VERSION {
        return Err(DecodeError::UnknownVersion { found });
    }
    let at = input.position();
    if input.tag()? != tag {
        return Err(DecodeError::BadTag { at });
    }
    let value = fields(&mut input)?;
    input.finish()?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details() -> Details {
        let mut notes = BTreeMap::new();
        let _none = notes.insert("label".to_owned(), "note".to_owned());
        let _none = notes.insert("grant:person-a".to_owned(), "{}".to_owned());
        Details {
            owner: Some("tenant-1\u{1f}host\u{0}person-a".to_owned()),
            profile: Some("notes-en".to_owned()),
            notes,
        }
    }

    // covers: REQ-SERVER-040
    #[test]
    fn details_read_back_whole_and_empty() {
        assert_eq!(Details::decode(&details().encode()), Ok(details()));
        assert_eq!(
            Details::decode(&Details::default().encode()),
            Ok(Details::default())
        );
    }

    // covers: REQ-SERVER-040
    #[test]
    fn details_cut_short_longer_or_of_another_version_do_not_read() {
        let bytes = details().encode();
        let short = bytes
            .get(..bytes.len().saturating_sub(1))
            .unwrap_or_default();
        assert!(Details::decode(short).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Details::decode(&longer).is_err());
        let mut other = bytes;
        if let Some(version) = other.get_mut(2) {
            *version = 2;
        }
        assert_eq!(
            Details::decode(&other),
            Err(DecodeError::UnknownVersion { found: 2 })
        );
    }

    // covers: REQ-SERVER-040
    #[test]
    fn an_ack_reads_back_and_is_never_taken_for_details_or_a_hold() {
        let bytes = details().encode();
        let acked = encode_acked(Seq(41));
        assert_eq!(decode_acked(&acked), Ok(Seq(41)));
        assert!(decode_acked(&bytes).is_err(), "details are not an ack");
        assert!(Details::decode(&acked).is_err(), "an ack is not details");
        let hold_like = [0_u8, 1, 1, 1];
        assert!(Details::decode(&hold_like).is_err());
    }
}
