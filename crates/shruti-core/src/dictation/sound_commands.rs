//! Commands about sound: frames, cuts, discards, pause and stop. Each checks its part at the
//! gate first: a committed part hears nothing more, and every limit is a typed answer.

use crate::base::units::{PartNo, SampleOffset, Samples};
use crate::dictation::stepper::Stepper;
use crate::dictation::work::Resolution;
use crate::model::command::Frame;
use crate::model::event::EventKind;
use crate::model::outcome::{Answer, Refused};
use crate::model::step::Note;
use crate::model::wish::Wish;
use crate::sound::store::Admitted;

impl Stepper<'_> {
    /// Checks that a command may touch this part. `Err` carries the answer.
    fn part_gate(&self, part: PartNo) -> Result<(), Answer> {
        if self.durable.finished {
            return Err(Answer::Refused(Refused::Finished));
        }
        if part < self.durable.next_commit || self.work.is_in_hand(part) {
            return Err(Answer::AlreadyHad);
        }
        if self
            .durable
            .stopping
            .is_some_and(|next_part| part >= next_part)
        {
            return Err(Answer::Refused(Refused::Stopping));
        }
        let limits = self.settings.limits();
        if u64::from(part.0) >= limits.parts_max {
            return Err(Answer::Refused(Refused::OverLimit { limit: "parts_max" }));
        }
        let known = self.work.sound.get(part).is_some();
        if !known && !self.has_room_for_new_work() {
            return Err(Answer::Refused(Refused::OverLimit {
                limit: "events_max",
            }));
        }
        let ahead = u64::from(part.0.saturating_sub(self.durable.next_commit.0));
        if ahead >= limits.open_parts_max {
            return Err(Answer::Refused(Refused::OverLimit {
                limit: "open_parts_max",
            }));
        }
        Ok(())
    }

    /// A frame of sound.
    pub fn on_sound(&mut self, frame: &Frame) {
        if let Err(answer) = self.part_gate(frame.part) {
            return self.answer(answer);
        }
        if self.durable.paused {
            return self.answer(Answer::Refused(Refused::Paused));
        }
        if frame.part_start < self.durable.last_end {
            return self.answer(Answer::Refused(Refused::Conflict {
                rule: "parts do not overlap",
            }));
        }
        match self
            .work
            .sound
            .admit(frame, self.settings.keeps_sound(), self.now)
        {
            Admitted::Taken => {
                self.work.saw(frame.part);
                self.answer(Answer::Taken);
            }
            Admitted::AlreadyHad => self.answer(Answer::AlreadyHad),
            Admitted::Refused(refused) => self.answer(Answer::Refused(refused)),
            Admitted::AtLimit => {
                self.cut_at_received(frame.part);
                self.answer(Answer::Refused(Refused::OverLimit {
                    limit: "part_ms_max",
                }));
            }
        }
    }

    /// The client cut a part.
    pub fn on_cut(&mut self, part: PartNo, part_start: SampleOffset, length: Samples) {
        if let Err(answer) = self.part_gate(part) {
            return self.answer(answer);
        }
        if part_start < self.durable.last_end {
            return self.answer(Answer::Refused(Refused::Conflict {
                rule: "parts do not overlap",
            }));
        }
        let answer = match self.work.sound.cut(part, part_start, (length, self.now)) {
            Admitted::Taken => {
                self.work.saw(part);
                Answer::Taken
            }
            Admitted::AlreadyHad => Answer::AlreadyHad,
            Admitted::Refused(refused) => Answer::Refused(refused),
            Admitted::AtLimit => Answer::Refused(Refused::OverLimit {
                limit: "part_ms_max",
            }),
        };
        self.answer(answer);
    }

    /// The client discarded a part: no speech. A hearing under way is given up.
    pub fn on_discard(&mut self, part: PartNo) {
        if part < self.durable.next_commit
            || self.work.done.get(&part) == Some(&Resolution::Discarded)
        {
            return self.answer(Answer::AlreadyHad);
        }
        if !self.work.is_in_hand(part) {
            if let Err(answer) = self.part_gate(part) {
                return self.answer(answer);
            }
        }
        if let Some(hearing) = self.work.hearings.remove(&part) {
            hearing
                .hearing
                .waiting_wishes()
                .into_iter()
                .for_each(|wish| self.wish(Wish::Forget(wish)));
        }
        self.work.sound.release(part);
        let _reading = self.work.readings.remove(&part);
        self.work.saw(part);
        let _previous = self.work.done.insert(part, Resolution::Discarded);
        self.answer(Answer::Taken);
    }

    /// Pause: parts not cut are cut at what arrived.
    pub fn on_pause(&mut self) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if self.durable.paused {
            return self.answer(Answer::AlreadyHad);
        }
        self.emit(EventKind::Paused);
        self.cut_open_parts();
        self.answer(Answer::Taken);
    }

    /// Unpause.
    pub fn on_unpause(&mut self) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if !self.durable.paused {
            return self.answer(Answer::AlreadyHad);
        }
        self.emit(EventKind::Unpaused);
        self.answer(Answer::Taken);
    }

    /// Stop: the dictation ends once parts before `next_part` are done.
    pub fn on_stop(&mut self, next_part: PartNo) {
        match self.durable.stopping {
            Some(known) if known == next_part => return self.answer(Answer::AlreadyHad),
            Some(_) => return self.answer(Answer::Refused(Refused::Conflict { rule: "one stop" })),
            None => {}
        }
        let below_seen = self
            .work
            .highest_seen
            .is_some_and(|highest| highest >= next_part);
        if next_part < self.durable.next_commit || below_seen {
            return self.answer(Answer::Refused(Refused::Conflict {
                rule: "stop counts every part",
            }));
        }
        self.emit(EventKind::Stopping { next_part });
        self.cut_open_parts();
        self.answer(Answer::Taken);
    }

    /// Cuts every part not cut yet at what arrived.
    fn cut_open_parts(&mut self) {
        for part in self.work.sound.parts_held() {
            self.cut_at_received(part);
        }
    }

    /// While stopping, cuts parts that had no frame for `part_wait`: their cut will not come.
    pub fn cut_quiet_parts(&mut self) {
        if self.durable.stopping.is_none() {
            return;
        }
        let wait = crate::base::units::DurationMs(self.settings.limits().part_wait_ms);
        let now = self.now;
        for _ in 0..self.work.sound.slot_count() {
            let quiet =
                self.work.sound.held().find(|slot| {
                    slot.length.is_none() && slot.last_frame_at.after(wait).has_come(now)
                });
            let Some(part) = quiet.and_then(|slot| slot.part) else {
                return;
            };
            self.cut_at_received(part);
        }
    }

    /// Cuts a part at the end of what arrived, if it has no cut yet, and tells the client.
    fn cut_at_received(&mut self, part: PartNo) {
        let Some(slot) = self.work.sound.get(part) else {
            return;
        };
        if slot.length.is_some() {
            return;
        }
        let (start, length) = (slot.start, Samples(slot.covered.end()));
        let _cut = self.work.sound.cut(part, start, (length, self.now));
        self.note(Note::CutByEngine { part, length });
    }
}
