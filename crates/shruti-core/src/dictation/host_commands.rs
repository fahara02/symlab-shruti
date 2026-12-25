//! Commands of the host that change what placement works with: a new placement asked for when
//! nothing new was heard, and a field added to the layout without a new start. Both are events,
//! so a rebuild gives the same layout; a placement under way is answered first.

use std::sync::Arc;

use crate::dictation::stepper::Stepper;
use crate::model::event::EventKind;
use crate::model::layout::FieldDraft;
use crate::model::outcome::{Answer, Ignored, Refused};

impl Stepper<'_> {
    /// The host asks for a new placement. Without one under way the wish follows in this step;
    /// with one under way, once it is answered. Asked again before that, still one wish.
    pub fn on_place_again(&mut self) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if !self.settings.placement() {
            return self.answer(Answer::Ignored(Ignored::PlacementOff));
        }
        self.emit(EventKind::PlaceAsked);
        self.work.place_needed = true;
        self.answer(Answer::Taken);
    }

    /// Adds a field at the end of the layout, checked as the settings are; a field the check
    /// refuses changes nothing. Items keep their places, and a new placement is asked for.
    pub fn on_add_field(&mut self, field: &FieldDraft) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if self.settings.with_field(field).is_err() {
            return self.answer(Answer::Refused(Refused::BadField));
        }
        self.emit(EventKind::FieldAdded(Box::new(field.clone())));
        if let Some(settings) = &self.durable.settings {
            self.settings = Arc::clone(settings);
        }
        self.work.place_needed = true;
        self.answer(Answer::Taken);
    }
}
