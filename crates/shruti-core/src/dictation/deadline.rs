//! The next deadline: the earliest moment at which the dictation would act by itself. A host
//! that ticks at that moment never waits longer than it must, and never polls.

use crate::base::units::{DurationMs, TimeMs};
use crate::dictation::stepper::Stepper;

impl Stepper<'_> {
    /// The earliest moment something falls due, or `None` when nothing waits.
    #[must_use]
    pub fn next_deadline(&self) -> Option<TimeMs> {
        let wait = DurationMs(self.settings.limits().part_wait_ms);
        let asks = self
            .work
            .hearings
            .values()
            .filter_map(|work| work.hearing.next_until());
        let live = self.work.live.map(|live| live.until);
        let place = self.work.place.as_ref().map(|place| place.until);
        let waiting_sound = self.work.sound.held().filter(|slot| {
            slot.part
                .is_some_and(|part| !self.work.hearings.contains_key(&part))
        });
        let sound = waiting_sound.filter_map(|slot| match (slot.length, slot.cut_at) {
            (Some(_), Some(cut_at)) if !slot.is_complete() => Some(cut_at.after(wait)),
            (None, _) if self.cut_will_not_come(slot.part) => Some(slot.last_frame_at.after(wait)),
            (Some(_) | None, _) => None,
        });
        let missing = self.work.missing_since.map(|(_, since)| since.after(wait));
        let held = self.work.reserved.values().map(|held| held.until);
        let due = asks
            .chain(live)
            .chain(place)
            .chain(sound)
            .chain(missing)
            .chain(held);
        due.filter(|moment| *moment > self.now).min()
    }
}
