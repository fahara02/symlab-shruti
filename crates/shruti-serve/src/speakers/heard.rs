//! What the worlds tell the speakers of each heard part: the recogniser's own speaker turns,
//! kept by dictation, part and recogniser (bounded, the oldest going first), and the part's
//! sound for a sidecar that tells speakers apart. Nothing of it holds a hearing: keeping turns
//! is a map insert, and the sound goes to a bounded queue or not at all.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use shruti_hear::SpeakerTurn;

/// The most parts whose turns are kept over every dictation; past it the oldest go.
const KEPT_MAX: usize = 50_000;

/// Takes a heard part's sound for a sidecar, without waiting: a full queue drops it.
pub trait SoundTap: Send + Sync {
    /// The samples of a part of a dictation, at their rate, as they were heard.
    fn heard(&self, part: (&str, u32), sound: &[i16], sample_rate: u32);
}

/// A part, by dictation, part and recogniser.
type Key = (String, u32, String);

/// The turns kept, with the order they were kept in.
#[derive(Default)]
struct Kept {
    turns: BTreeMap<Key, (u64, Vec<SpeakerTurn>)>,
    by_order: BTreeMap<u64, Key>,
    next: u64,
}

/// What the worlds tell the speakers.
#[derive(Default)]
pub struct Ears {
    kept: Mutex<Kept>,
    tap: OnceLock<Arc<dyn SoundTap>>,
}

impl Ears {
    /// Keeps the turns a recogniser gave for a part, in place of any it gave before.
    pub fn keep(&self, (dictation, part): (&str, u32), recogniser: &str, turns: Vec<SpeakerTurn>) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (dictation.to_owned(), part, recogniser.to_owned());
        if let Some((order, _old)) = kept.turns.remove(&key) {
            let _gone = kept.by_order.remove(&order);
        }
        if kept.turns.len() >= KEPT_MAX
            && let Some((_order, oldest)) = kept.by_order.pop_first()
        {
            let _gone = kept.turns.remove(&oldest);
        }
        let order = kept.next;
        kept.next = order.saturating_add(1);
        let _none = kept.by_order.insert(order, key.clone());
        let _none = kept.turns.insert(key, (order, turns));
    }

    /// Takes the turns a recogniser gave for a part; none when it gave none.
    pub fn take(&self, (dictation, part): (&str, u32), recogniser: &str) -> Vec<SpeakerTurn> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (dictation.to_owned(), part, recogniser.to_owned());
        let Some((order, turns)) = kept.turns.remove(&key) else {
            return Vec::new();
        };
        let _gone = kept.by_order.remove(&order);
        turns
    }

    /// Forgets every part of a dictation (it finished).
    pub fn forget(&self, dictation: &str) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let gone: Vec<(Key, u64)> = kept
            .turns
            .iter()
            .filter(|((owner, _, _), _)| owner == dictation)
            .map(|(key, (order, _))| (key.clone(), *order))
            .collect();
        for (key, order) in gone {
            let _turns = kept.turns.remove(&key);
            let _key = kept.by_order.remove(&order);
        }
    }

    /// Sets where heard sound goes (once; a sidecar's queue).
    pub fn tap(&self, tap: Arc<dyn SoundTap>) {
        let _first = self.tap.set(tap);
    }

    /// Whether heard sound is wanted (a sidecar is set).
    #[must_use]
    pub fn wants_sound(&self) -> bool {
        self.tap.get().is_some()
    }

    /// Gives a heard part's sound to the sidecar's queue, when there is one.
    pub fn sound(&self, (dictation, part): (&str, u32), sound: &[i16], sample_rate: u32) {
        if let Some(tap) = self.tap.get() {
            tap.heard((dictation, part), sound, sample_rate);
        }
    }
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    // covers: REQ-SPEAKERS-007
    #[test]
    fn turns_are_kept_by_part_and_recogniser_and_taken_once() {
        let ears = Ears::default();
        let turn = SpeakerTurn::new((0, 1), "spk_0", None).unwrap();
        ears.keep(("d", 3), "cloud", vec![turn.clone()]);
        assert!(
            ears.take(("d", 3), "other").is_empty(),
            "another recogniser's part"
        );
        assert_eq!(ears.take(("d", 3), "cloud"), vec![turn.clone()]);
        assert!(ears.take(("d", 3), "cloud").is_empty(), "taken once");
        ears.keep(("d", 4), "cloud", vec![turn.clone()]);
        ears.keep(("e", 4), "cloud", vec![turn]);
        ears.forget("d");
        assert!(ears.take(("d", 4), "cloud").is_empty());
        assert_eq!(ears.take(("e", 4), "cloud").len(), 1);
        assert!(!ears.wants_sound());
    }
}
