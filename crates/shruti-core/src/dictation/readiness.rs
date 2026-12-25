//! Ready to sign: what still stands between a dictation and the person's signature. Open
//! questions, items to confirm, words not placed (left out by every item, or shown as not
//! placed), instruction words, parts that were never heard or never arrived, and parts still
//! being heard or awaited. Read from the state as it is; nothing changes and no event is made.

use crate::base::units::{ItemId, PartNo, QuestionId};
use crate::dictation::machine::Dictation;
use crate::model::event::EventKind;
use crate::model::item::{Certainty, Owner, Place};
use crate::model::words::Span;

/// What stands between a dictation and its signature. `Debug` shows ids and spans, never words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Readiness {
    /// Questions the person has not answered.
    pub questions: Vec<QuestionId>,
    /// The engine's items shown to be confirmed: in doubt, or touching an open question.
    pub to_confirm: Vec<ItemId>,
    /// Live words no item and no question holds, as runs: implicit words not placed.
    pub not_placed: Vec<Span>,
    /// The engine's items shown as not placed.
    pub shown_not_placed: Vec<ItemId>,
    /// The engine's items of words said to steer the dictation, such as spoken headings. They
    /// are listed for the person to see; they keep nothing from being ready.
    pub instructions: Vec<ItemId>,
    /// Parts whose sound came and could not be heard, and whose text has not come later.
    pub not_heard: Vec<PartNo>,
    /// Runs of parts that never arrived, first and last.
    pub missing: Vec<(PartNo, PartNo)>,
    /// Parts being heard, or heard and waiting for their turn to be written.
    pub being_heard: Vec<PartNo>,
    /// Parts not written yet that the dictation still awaits, first and last.
    pub awaited: Option<(PartNo, PartNo)>,
    /// The dictation broke a rule of its own and takes nothing more.
    pub broken: bool,
    /// Nothing doubtful is left: every list above is empty but the instructions.
    pub ready: bool,
}

impl Dictation {
    /// What stands between this dictation and its signature, as it is now.
    ///
    /// ```
    /// use shruti_core::*;
    /// let mut draft = SettingsDraft::default();
    /// draft.language = "en".to_owned();
    /// draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
    /// draft.recognisers.push(RecogniserDraft::new("local"));
    /// let (dictation, _) = Dictation::start(Settings::check(&draft).expect("valid"), TimeMs(0));
    /// assert!(dictation.readiness().ready);
    /// ```
    #[must_use]
    pub fn readiness(&self) -> Readiness {
        let mut readiness = self.board_readiness();
        self.sound_readiness(&mut readiness);
        readiness.broken = self.fault().is_some();
        readiness.ready = !readiness.broken
            && readiness.questions.is_empty()
            && readiness.to_confirm.is_empty()
            && readiness.not_placed.is_empty()
            && readiness.shown_not_placed.is_empty()
            && readiness.not_heard.is_empty()
            && readiness.missing.is_empty()
            && readiness.being_heard.is_empty()
            && readiness.awaited.is_none();
        readiness
    }

    /// Questions, items and words of the board.
    fn board_readiness(&self) -> Readiness {
        let board = self.board();
        let engine = || {
            board
                .items
                .iter()
                .filter(|item| item.owner == Owner::Engine)
        };
        let in_place = |wanted: &Place| {
            let items = engine().filter(|item| item.place == *wanted);
            items.map(|item| item.id).collect::<Vec<_>>()
        };
        let to_confirm = engine().filter(|item| item.certainty == Certainty::ToConfirm);
        let left_out = board.left_out_items().into_iter();
        Readiness {
            questions: board.questions.keys().copied().collect(),
            to_confirm: to_confirm.map(|item| item.id).collect(),
            not_placed: left_out.flat_map(|item| item.spans).collect(),
            shown_not_placed: in_place(&Place::NotPlaced),
            instructions: in_place(&Place::Instruction),
            ..Readiness::default()
        }
    }

    /// Parts not heard, missing, being heard and awaited.
    fn sound_readiness(&self, readiness: &mut Readiness) {
        let unheard = &self.durable().unheard;
        for event in self.events() {
            if let EventKind::NotHeard(not_heard) = &event.kind {
                if unheard.contains(&not_heard.part) {
                    readiness.not_heard.push(not_heard.part);
                }
            }
            if let EventKind::Missing(missing) = &event.kind {
                if unheard.range(missing.part..=missing.last).next().is_some() {
                    readiness.missing.push((missing.part, missing.last));
                }
            }
        }
        readiness.being_heard = self.parts_in_hand();
        if self.is_finished() {
            return;
        }
        let next = self.next_commit();
        let stopping = self.durable().stopping;
        let before_stop = stopping.and_then(|stop| stop.0.checked_sub(1)).map(PartNo);
        let seen = self.highest_seen();
        let last = seen.max(before_stop).filter(|last| *last >= next);
        readiness.awaited = last.map(|last| (next, last));
    }
}
