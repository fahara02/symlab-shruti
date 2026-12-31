//! The speakers a room keeps: the last of each part, at most [`KEPT_PARTS_MAX`] parts (the
//! lowest numbers go first), sent to every session when they come and again to a session that
//! attaches.

use std::collections::BTreeMap;

use super::Room;
use crate::message::ServerMessage;
use crate::speakers::{Delivered, Speakers};

/// The most parts whose speakers one dictation keeps.
pub(crate) const KEPT_PARTS_MAX: usize = 4_096;

/// The speakers of a dictation's parts, by part.
#[derive(Debug, Default)]
pub(crate) struct Kept(BTreeMap<u32, Speakers>);

impl Kept {
    /// Keeps a part's speakers in place of what it had; the lowest part goes when full.
    fn keep(&mut self, speakers: Speakers) {
        let _old = self.0.insert(speakers.part.0, speakers);
        while self.0.len() > KEPT_PARTS_MAX {
            let _gone = self.0.pop_first();
        }
    }

    /// Every part's speakers as messages, by part.
    pub(crate) fn messages(&self) -> impl Iterator<Item = ServerMessage> + '_ {
        self.0
            .values()
            .map(|speakers| ServerMessage::Speakers(Box::new(speakers.clone())))
    }
}

impl Room {
    /// Keeps a part's speakers and sends them to every session; nothing for an ended dictation.
    pub(crate) fn speakers(&mut self, speakers: Speakers) -> Delivered {
        if self.ended.is_some() {
            return Delivered::Gone;
        }
        let message = ServerMessage::Speakers(Box::new(speakers.clone()));
        self.speakers.keep(speakers);
        self.send_to_all(&[message]);
        Delivered::Sent
    }
}
