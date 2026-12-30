//! The packets of Sankshep parts, kept beside the dictation while its parts are heard and
//! forwarded: by dictation and part, bounded in bytes, the oldest part first to go. A part that
//! went is heard from its decoded samples and forwarded as WAV; nothing else changes.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

/// One part's packets and digests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The packets, as the client sent them.
    pub packets: Arc<[Vec<u8>]>,
    /// Samples at 16 kHz dropped from the start of the decoded sound.
    pub pre_skip: u32,
    /// The part's samples.
    pub samples: u32,
    /// The digest of the packets (`compressedSha256`).
    pub compressed_sha256: String,
    /// The digest of the decoded samples (`soundSha256`), to know the clip heard is this part.
    pub sound_sha256: String,
}

impl Kept {
    /// Its size in bytes, as the bound counts it.
    fn bytes(&self) -> u64 {
        let packets: usize = self.packets.iter().map(Vec::len).sum();
        u64::try_from(packets)
            .unwrap_or(u64::MAX)
            .saturating_add(64)
    }

    /// The part's Ogg file (`audio/ogg; codecs=opus`).
    #[must_use]
    pub fn ogg(&self) -> Vec<u8> {
        let head = shruti_sankshep_sidecar::ogg::Head {
            pre_skip: self.pre_skip,
            samples: self.samples,
        };
        shruti_sankshep_sidecar::ogg::mux(head, &self.packets)
    }
}

/// What the store holds.
#[derive(Default)]
struct Inner {
    parts: BTreeMap<(String, u32), Arc<Kept>>,
    order: VecDeque<(String, u32)>,
    bytes: u64,
    evicted: u64,
}

/// The kept packets of every dictation.
pub struct Store {
    inner: Mutex<Inner>,
    bytes_max: u64,
}

impl Store {
    /// An empty store of at most `bytes_max` bytes.
    #[must_use]
    pub fn new(bytes_max: u64) -> Store {
        Store {
            inner: Mutex::new(Inner::default()),
            bytes_max,
        }
    }

    /// Keeps a part's packets (the same part again replaces them); the oldest go while full.
    pub fn keep(&self, dictation: &str, part: u32, kept: Kept) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (dictation.to_owned(), part);
        remove(&mut inner, &key);
        let size = kept.bytes();
        if size > self.bytes_max {
            return;
        }
        while inner.bytes.saturating_add(size) > self.bytes_max {
            let Some(oldest) = inner.order.front().cloned() else {
                break;
            };
            remove(&mut inner, &oldest);
            inner.evicted = inner.evicted.saturating_add(1);
        }
        inner.bytes = inner.bytes.saturating_add(size);
        inner.order.push_back(key.clone());
        let _none = inner.parts.insert(key, Arc::new(kept));
    }

    /// A part's packets, if they are still kept.
    #[must_use]
    pub fn get(&self, dictation: &str, part: u32) -> Option<Arc<Kept>> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.parts.get(&(dictation.to_owned(), part)).cloned()
    }

    /// Parts that went to make room, since the start.
    #[must_use]
    pub fn evicted(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .evicted
    }
}

/// Takes a part out, if it is there.
fn remove(inner: &mut Inner, key: &(String, u32)) {
    if let Some(gone) = inner.parts.remove(key) {
        inner.bytes = inner.bytes.saturating_sub(gone.bytes());
        inner.order.retain(|kept| kept != key);
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    fn kept(bytes: usize) -> Kept {
        Kept {
            packets: vec![vec![0_u8; bytes]].into(),
            pre_skip: 0,
            samples: 320,
            compressed_sha256: "c".to_owned(),
            sound_sha256: "s".to_owned(),
        }
    }

    // covers: REQ-SANKSHEP-005
    #[test]
    fn the_store_is_bounded_and_the_oldest_part_goes_first() {
        let store = Store::new(3 * (100 + 64));
        for part in 0..3 {
            store.keep("d", part, kept(100));
        }
        assert!(store.get("d", 0).is_some());
        store.keep("d", 3, kept(100));
        assert!(store.get("d", 0).is_none());
        assert!(store.get("d", 3).is_some());
        assert_eq!(store.evicted(), 1);
        store.keep("d", 3, kept(100));
        assert!(store.get("d", 1).is_some());
        store.keep("e", 0, kept(10_000));
        assert!(store.get("e", 0).is_none());
    }
}
