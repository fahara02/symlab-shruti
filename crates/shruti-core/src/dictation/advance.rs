//! What the dictation does by itself after every command: give up on wishes whose time came,
//! start hearing parts that are complete or waited for long enough, ask recognisers within the
//! limit of parallel hearings, and resolve hearings that are done.

use crate::base::units::{DurationMs, PartNo, SampleOffset, Samples};
use crate::dictation::stepper::Stepper;
use crate::dictation::work::{PartHearing, Resolution};
use crate::model::outcome::Failure;
use crate::model::phrase::{Doubt, Gap, NotHeard, NotHeardReason, Phrase, Stretch};
use crate::model::wish::{HearWish, Wish};
use crate::recognition::compare::disputes;
use crate::recognition::hearing::{Heard, Hearing};

impl Stepper<'_> {
    /// Gives up on every wish whose time has come.
    pub fn expire_deadlines(&mut self) {
        let now = self.now;
        let mut expired = Vec::new();
        for (part, work) in &mut self.work.hearings {
            expired.extend(
                work.hearing
                    .expire(now)
                    .into_iter()
                    .map(|(who, wish)| (*part, who, wish)),
            );
        }
        for (part, recogniser, wish) in expired {
            self.failure(Failure::HearingTimedOut { part, recogniser });
            self.wish(Wish::Forget(wish));
        }
        if let Some(live) = self.work.live.filter(|live| live.until.has_come(now)) {
            self.work.live = None;
            self.failure(Failure::LiveFailed { part: live.part });
            self.wish(Wish::Forget(live.wish));
        }
        if let Some(place) = self.work.place.take_if(|place| place.until.has_come(now)) {
            self.placement_failed(Failure::PlacementFailed { wish: place.wish });
            self.wish(Wish::Forget(place.wish));
        }
    }

    /// Starts hearing every part that is complete, or cut and waited for long enough.
    pub fn start_hearings(&mut self) {
        let wait = DurationMs(self.settings.limits().part_wait_ms);
        let now = self.now;
        let ready = |slot: &&crate::sound::part::PartSound| {
            let waited = slot
                .cut_at
                .is_some_and(|cut_at| cut_at.after(wait).has_come(now));
            slot.length.is_some() && (slot.is_complete() || waited)
        };
        for _ in 0..self.work.sound.slot_count() {
            let hearings = &self.work.hearings;
            let not_heard = |slot: &&crate::sound::part::PartSound| {
                slot.part.is_some_and(|part| !hearings.contains_key(&part))
            };
            let next = self.work.sound.held().filter(ready).filter(not_heard);
            let next = next.min_by_key(|slot| slot.part);
            let Some((Some(part), start, Some(length))) =
                next.map(|slot| (slot.part, slot.start, slot.length))
            else {
                return;
            };
            self.begin_hearing(part, start, length);
        }
    }

    /// Takes a part's sound out of the store and starts its hearing, unless there is nothing to
    /// hear: an empty part is discarded, one with no sound or too many gaps is not heard.
    fn begin_hearing(&mut self, part: PartNo, start: SampleOffset, length: Samples) {
        let gaps = self.work.sound.gaps(part, length);
        let clip = self.work.sound.clip(part, length);
        let arrived = self
            .work
            .sound
            .get(part)
            .map_or(0, |slot| slot.covered.end());
        let _reading = self.work.readings.remove(&part);
        let gap_count = u64::try_from(gaps.len()).unwrap_or(u64::MAX);
        let resolution = if length.0 == 0 {
            Some(Resolution::Discarded)
        } else if arrived == 0 || gap_count > self.settings.limits().part_gaps_max {
            let reason = NotHeardReason::TooManyGaps;
            let gaps = gaps.clone();
            Some(Resolution::NotHeard(NotHeard {
                part,
                start,
                length,
                reason,
                gaps,
            }))
        } else {
            None
        };
        if let Some(resolution) = resolution {
            self.work.sound.release(part);
            let _previous = self.work.done.insert(part, resolution);
            return;
        }
        let language = self.durable.language_of(part).to_owned();
        let hearing = self.new_hearing(&language);
        let work = PartHearing {
            hearing,
            clip,
            start,
            length,
            gaps,
            language,
        };
        let _previous = self.work.hearings.insert(part, work);
    }

    /// A hearing by the recognisers of a language, within the part's budget.
    fn new_hearing(&self, language: &str) -> Hearing {
        let candidates = self.settings.recognisers_for(language);
        let wanted = if self.settings.second_hearing() { 2 } else { 1 };
        let budget = DurationMs(self.settings.limits().part_budget_ms);
        Hearing::new(candidates, wanted, self.now.after(budget))
    }

    /// Asks recognisers for parts in spoken order, within the limit of parallel hearings.
    pub fn ask_recognisers(&mut self) {
        let limit = usize::try_from(self.settings.limits().parallel_hearings_max).unwrap_or(1);
        let hearings = self.work.hearings.values();
        let waiting: usize = hearings.map(|work| work.hearing.waiting_count()).sum();
        let mut room = limit.saturating_sub(waiting);
        let mut next = self.work.hearings.keys().next().copied();
        while let Some(part) = next {
            while room > 0 && self.ask_one(part) {
                room = room.saturating_sub(1);
            }
            next = self
                .work
                .hearings
                .range(part.next()..)
                .next()
                .map(|(part, _)| *part);
        }
    }

    /// Asks the next recogniser for a part, if one is due. False when none was asked.
    fn ask_one(&mut self, part: PartNo) -> bool {
        let Some(work) = self.work.hearings.get(&part) else {
            return false;
        };
        if work.hearing.asks_due(self.now) == 0 {
            return false;
        }
        let Some(recogniser) = work.hearing.peek_next() else {
            return false;
        };
        let budget = self
            .settings
            .recogniser(recogniser)
            .map(|r| r.answer_budget());
        let until = self.now.after(budget.unwrap_or_default());
        let second = work.hearing.wants_second() && work.hearing.in_hand() > 0;
        let wish = self.wish_id();
        let Some(work) = self.work.hearings.get_mut(&part) else {
            return false;
        };
        let Some(asked) = work.hearing.ask_next(wish, until) else {
            return false;
        };
        let words = self
            .settings
            .language(&work.language)
            .map(|language| language.words());
        self.step.wishes.push(Wish::Hear(HearWish {
            id: wish,
            part,
            recogniser: asked,
            language: work.language.clone(),
            words: words.unwrap_or_default(),
            sound: work.clip.clone(),
            sample_rate: self.settings.sample_rate(),
            until,
            request_key: request_key(part, asked, (&work.language, &work.clip)),
            second,
        }));
        true
    }

    /// Resolves every hearing that is done and releases its sound.
    pub fn finish_hearings(&mut self) {
        let done: Vec<PartNo> = self
            .work
            .hearings
            .iter()
            .filter(|(_, work)| work.hearing.is_done(self.now))
            .map(|(part, _)| *part)
            .collect();
        for part in done {
            let Some(work) = self.work.hearings.remove(&part) else {
                continue;
            };
            self.work.sound.release(part);
            let resolution = match work.hearing.outcome() {
                Ok(heard) => self.phrase_of(part, &work, heard),
                Err(reason) => Resolution::NotHeard(NotHeard {
                    part,
                    start: work.start,
                    length: work.length,
                    reason,
                    gaps: work.gaps,
                }),
            };
            let _previous = self.work.done.insert(part, resolution);
        }
    }

    /// The phrase of a heard part, with the disputes of its two hearings.
    fn phrase_of(&self, part: PartNo, work: &PartHearing, heard: Heard) -> Resolution {
        let low = self.settings.low_confidence();
        let language = self.settings.language(&work.language);
        let found = match (&heard.second, language) {
            (Some(second), Some(language)) => {
                disputes(heard.text.as_str(), second.as_str(), language)
            }
            (Some(_) | None, _) => Vec::new(),
        };
        let doubt = Doubt {
            provisional: self
                .settings
                .recogniser(heard.recogniser)
                .is_some_and(|r| r.is_fallback()),
            low_confidence: heard.confidence.is_some_and(|value| value < low),
            unchecked: work.hearing.wants_second() && heard.second.is_none(),
            disputed: !found.is_empty(),
            unasked: false,
        };
        let times = times_on_clock(work, &heard.times, self.settings.sample_rate());
        let phrase = Phrase {
            part,
            start: work.start,
            length: work.length,
            text: heard.text,
            language: work.language.clone(),
            recogniser: heard.recogniser,
            confidence: heard.confidence,
            doubt,
            gaps: gaps_of(work),
            times,
        };
        Resolution::Heard(Box::new(phrase), found)
    }
}

/// The gaps of a part being heard.
fn gaps_of(work: &PartHearing) -> Vec<Gap> {
    work.gaps.clone()
}

/// A key that stays the same for the same part, recogniser, language and sound, whatever the
/// epoch or the wish number: an FNV-1a digest of their encoding.
fn request_key(
    part: PartNo,
    recogniser: crate::base::units::RecogniserNo,
    (language, clip): (&str, &crate::base::clip::Clip),
) -> u64 {
    let mut out = crate::encoding::writer::Encoder::new();
    out.u64(u64::from(part.0));
    out.u64(u64::from(recogniser.0));
    out.text(language);
    for sample in clip.samples() {
        out.i64(i64::from(*sample));
    }
    out.digest()
}

/// Word times from the start of a part, moved onto the dictation's clock.
fn times_on_clock(
    work: &PartHearing,
    times: &[crate::model::answer::WordTime],
    rate: crate::base::units::SampleRate,
) -> Vec<Stretch> {
    let at = |ms: u32| {
        let offset = rate.samples_in(crate::base::units::DurationMs(u64::from(ms)));
        work.start.plus(offset).unwrap_or(work.start)
    };
    times
        .iter()
        .map(|time| Stretch {
            from: at(time.start_ms),
            to: at(time.end_ms),
        })
        .collect()
}
