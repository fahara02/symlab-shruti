//! Commands of the host that change what placement works with: a new placement asked for when
//! nothing new was heard, and a field added to the layout without a new start. Both are events,
//! so a rebuild gives the same layout; a placement under way is answered first. And parts held
//! for a speaker that was replaced before it sent them: work in hand, not kept over a rebuild (a
//! host that must keep a hold over a crash journals it and holds it again, as the hub does).

use std::sync::Arc;

use crate::base::units::{DurationMs, PartNo, SampleOffset};
use crate::dictation::stepper::Stepper;
use crate::dictation::work::Reserved;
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

    /// Holds parts `first` to `last` and the sound up to `end` for `wait_ms`, for a speaker that
    /// was replaced before it sent them. Refused when they lie before the next part to commit,
    /// beyond the open parts allowed, or when four holds are under way.
    pub fn on_reserve(&mut self, (first, last): (PartNo, PartNo), end: SampleOffset, wait_ms: u64) {
        if self.durable.finished {
            return self.answer(Answer::Refused(Refused::Finished));
        }
        let limits = self.settings.limits();
        let ahead = u64::from(last.0.saturating_sub(self.durable.next_commit.0));
        if first > last || first < self.durable.next_commit {
            let rule = "a hold starts at or after the next part and ends after it starts";
            return self.answer(Answer::Refused(Refused::Conflict { rule }));
        }
        if ahead >= limits.open_parts_max || self.work.reserved.len() >= RESERVED_MAX {
            return self.answer(Answer::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            }));
        }
        let until = self.now.after(DurationMs(wait_ms));
        let _earlier = self
            .work
            .reserved
            .insert(first, Reserved { last, end, until });
        self.work.saw(last);
        self.answer(Answer::Taken);
    }
}

/// The most holds under way at once.
const RESERVED_MAX: usize = 4;
