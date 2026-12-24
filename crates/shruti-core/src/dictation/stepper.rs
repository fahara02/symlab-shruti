//! The stepper: the context of one step. Events are numbered and applied one at a time as they
//! are made; if a rule breaks, the stepper stops emitting and the dictation goes back to the
//! state of its last good step (guarantee 4).

use std::sync::Arc;

use crate::base::fault::InternalFault;
use crate::base::units::{Seq, TimeMs, WishId};
use crate::dictation::durable::Durable;
use crate::dictation::work::Work;
use crate::model::event::{Event, EventKind};
use crate::model::outcome::{Answer, Failure};
use crate::model::settings::Settings;
use crate::model::step::{LiveWords, Note, Step};
use crate::model::wish::Wish;

/// The context of one step.
pub struct Stepper<'a> {
    /// The durable state.
    pub durable: &'a mut Durable,
    /// The work in hand.
    pub work: &'a mut Work,
    /// The settings.
    pub settings: Arc<Settings>,
    /// The step's moment.
    pub now: TimeMs,
    /// What the step caused so far.
    pub step: Step,
    /// The first broken rule, if any.
    pub fault: Option<InternalFault>,
}

impl Stepper<'_> {
    /// Numbers an event, applies it, and keeps it for the step.
    pub fn emit(&mut self, kind: EventKind) {
        if self.fault.is_some() {
            return;
        }
        let event = Event {
            seq: Seq(self.durable.last_seq.0.saturating_add(1)),
            at: self.now,
            kind,
        };
        match self.durable.apply(&event) {
            Ok(()) => self.step.events.push(event),
            Err(fault) => self.fault = Some(fault),
        }
    }

    /// A new wish id.
    pub fn wish_id(&mut self) -> WishId {
        self.work.wishes_made = self.work.wishes_made.saturating_add(1);
        WishId {
            epoch: self.durable.epoch,
            number: self.work.wishes_made,
        }
    }

    /// Sets the answer to the command.
    pub fn answer(&mut self, answer: Answer) {
        self.step.answer = answer;
    }

    /// Adds a wish.
    pub fn wish(&mut self, wish: Wish) {
        self.step.wishes.push(wish);
    }

    /// Adds a failure of the world.
    pub fn failure(&mut self, failure: Failure) {
        self.step.failures.push(failure);
    }

    /// Records a failed placement. A stopping dictation asks once more before it finishes, so
    /// that words are not left "not placed" by one fault at the end.
    pub fn placement_failed(&mut self, failure: Failure) {
        self.failure(failure);
        self.work.last_place_failed = true;
        self.retry_placement_at_stop();
    }

    /// Asks for one more placement when stopping after a failed one, once per dictation.
    pub fn retry_placement_at_stop(&mut self) {
        let stopping = self.durable.stopping.is_some();
        if stopping && self.work.last_place_failed && !self.work.place_retried {
            self.work.place_retried = true;
            self.work.place_needed = true;
        }
    }

    /// Adds a note for the client.
    pub fn note(&mut self, note: Note) {
        self.step.notes.push(note);
    }

    /// Adds live words.
    pub fn live(&mut self, words: LiveWords) {
        self.step.live.push(words);
    }

    /// True while events are left for new work beyond the reserve that lets work already begun
    /// finish (`LimitsDraft::events_reserve`).
    #[must_use]
    pub fn has_room_for_new_work(&self) -> bool {
        let limits = self.settings.limits();
        let left = limits.events_max.saturating_sub(self.durable.last_seq.0);
        left > limits.events_reserve()
    }

    /// True when the wish was made in this epoch and is not newer than the counter.
    #[must_use]
    pub fn was_made(&self, wish: WishId) -> bool {
        wish.epoch == self.durable.epoch && wish.number > 0 && wish.number <= self.work.wishes_made
    }
}
