//! Answers to wishes. Each is checked before it counts; a late, doubled or unknown answer is
//! harmless (DESIGN.md, "Recognition").

use std::collections::BTreeSet;

use crate::base::spoken::Spoken;
use crate::base::units::{PartNo, Samples, WishId};
use crate::dictation::stepper::Stepper;
use crate::dictation::work::LiveAsk;
use crate::model::answer::{Proposal, WishAnswer, WordTime};
use crate::model::event::EventKind;
use crate::model::item::{Change, Placement};
use crate::model::outcome::{Answer, AnswerFault, Failure, Ignored, PlacementFault};
use crate::model::step::LiveWords;
use crate::model::wish::Wish;
use crate::model::words::Source;
use crate::placement::validate::{PlaceContext, validate};
use crate::recognition::check::{AnswerContext, check_answer, fits_language};
use crate::recognition::hearing::AskState;

impl Stepper<'_> {
    /// Routes the answer of a wish to whoever awaits it.
    pub fn on_result(&mut self, wish: WishId, answer: &WishAnswer) {
        let hearing = self
            .work
            .hearings
            .iter()
            .find(|(_, work)| work.hearing.knows(wish));
        if let Some((part, _)) = hearing {
            let part = *part;
            return self.on_heard(part, wish, answer);
        }
        if let Some(live) = self.work.live.filter(|live| live.wish == wish) {
            return self.on_live(live, answer);
        }
        if self
            .work
            .place
            .as_ref()
            .is_some_and(|place| place.wish == wish)
        {
            return self.on_placed(answer);
        }
        let ignored = if self.was_made(wish) {
            Ignored::LateAnswer
        } else {
            Ignored::UnknownWish
        };
        self.answer(Answer::Ignored(ignored));
    }

    /// A recogniser's answer for a part.
    fn on_heard(&mut self, part: PartNo, wish: WishId, answer: &WishAnswer) {
        let waiting = self
            .work
            .hearings
            .get(&part)
            .and_then(|work| work.hearing.waiting(wish));
        let Some(recogniser) = waiting.map(|ask| ask.recogniser) else {
            return self.answer(Answer::Ignored(Ignored::LateAnswer));
        };
        let state = match answer {
            WishAnswer::Heard {
                text,
                confidence,
                provisional,
            } => {
                let said = (text, *confidence, &[][..]);
                self.judge_heard((part, recogniser), said, *provisional)
            }
            WishAnswer::HeardTimed {
                text,
                confidence,
                times,
                provisional,
            } => self.judge_heard((part, recogniser), (text, *confidence, times), *provisional),
            WishAnswer::Failed(why) => {
                self.failure(Failure::HearingFailed {
                    part,
                    recogniser,
                    why: *why,
                });
                AskState::Failed
            }
            WishAnswer::Live { .. } | WishAnswer::Placed(_) => {
                return self.answer(Answer::Ignored(Ignored::WrongKind));
            }
        };
        if let Some(work) = self.work.hearings.get_mut(&part) {
            let _recorded = work.hearing.record(wish, state);
        }
        self.answer(Answer::Taken);
    }

    /// The state an answer puts its ask in: silent when its text is empty or only spaces (its
    /// times and confidence then mean nothing), heard when text and times pass the checks.
    fn judge_heard(
        &mut self,
        (part, recogniser): (PartNo, crate::base::units::RecogniserNo),
        (text, confidence, times): (&Spoken, Option<crate::base::units::Permille>, &[WordTime]),
        provisional: bool,
    ) -> AskState {
        if text.as_str().trim().is_empty() {
            return AskState::Silent;
        }
        let checked = self
            .check_heard(part, text)
            .and_then(|()| self.check_times(part, text, times));
        match checked {
            Ok(()) => AskState::Heard {
                text: text.clone(),
                confidence,
                times: times.to_vec(),
                provisional,
            },
            Err(why) => {
                self.failure(Failure::AnswerRefused {
                    part,
                    recogniser,
                    why,
                });
                if why == AnswerFault::ForeignScript {
                    let _switched = self.switch_language(part, text);
                }
                AskState::Failed
            }
        }
    }

    /// Hears a part again in the language whose scripts its refused answer is written in, when
    /// the settings want it, nothing was heard yet, and the part was not switched before. The
    /// answers awaited in the first language are forgotten. True when it switched.
    fn switch_language(&mut self, part: PartNo, text: &Spoken) -> bool {
        let Some(work) = self.work.hearings.get(&part) else {
            return false;
        };
        if !self.settings.switch_language_by_script() || work.switched || work.hearing.has_answer()
        {
            return false;
        }
        let settings = std::sync::Arc::clone(&self.settings);
        let length = work.length;
        let other = settings.languages().iter().find(|language| {
            language.code() != work.language
                && fits_language(text.as_str(), language)
                && !self.candidates(language.code(), length).is_empty()
        });
        let Some(other) = other else {
            return false;
        };
        let hearing = self.new_hearing(other.code(), length);
        let Some(work) = self.work.hearings.get_mut(&part) else {
            return false;
        };
        let forgotten = work.hearing.waiting_wishes();
        work.hearing = hearing;
        work.language = other.code().to_owned();
        work.switched = true;
        forgotten
            .into_iter()
            .for_each(|wish| self.wish(Wish::Forget(wish)));
        true
    }

    /// Word times, when given, are one per word, never run backwards, and lie inside the part.
    fn check_times(
        &self,
        part: PartNo,
        text: &Spoken,
        times: &[WordTime],
    ) -> Result<(), AnswerFault> {
        if times.is_empty() {
            return Ok(());
        }
        let length = self
            .work
            .hearings
            .get(&part)
            .map_or(Samples(0), |work| work.length);
        let part_ms = self.settings.sample_rate().duration_of(length).0;
        let words = usize::try_from(crate::model::words::word_count(text.as_str())).unwrap_or(0);
        let inside = times
            .iter()
            .all(|time| time.start_ms <= time.end_ms && u64::from(time.end_ms) <= part_ms);
        let ordered = times
            .windows(2)
            .all(|pair| matches!(pair, [one, next] if one.start_ms <= next.start_ms));
        if times.len() != words || !inside || !ordered {
            return Err(AnswerFault::BadTimes);
        }
        Ok(())
    }

    /// Checks a recogniser's text against the language the part is heard in and its length.
    fn check_heard(&self, part: PartNo, text: &Spoken) -> Result<(), AnswerFault> {
        let work = self.work.hearings.get(&part);
        let length = work.map_or(Samples(0), |work| work.length);
        let code = work.map_or("", |work| work.language.as_str());
        self.check_text(code, text, length)
    }

    /// Checks text heard in a language, in sound `length` long.
    fn check_text(&self, code: &str, text: &Spoken, length: Samples) -> Result<(), AnswerFault> {
        let language = self
            .settings
            .language(code)
            .ok_or(AnswerFault::ForeignScript)?;
        let (limits, rate) = (self.settings.limits(), self.settings.sample_rate());
        check_answer(
            text,
            AnswerContext {
                language,
                limits,
                length,
                rate,
            },
        )
    }

    /// Live words of an open part.
    fn on_live(&mut self, live: LiveAsk, answer: &WishAnswer) {
        let text = match answer {
            WishAnswer::Live { text } => text,
            WishAnswer::Failed(_) => {
                self.work.live = None;
                self.failure(Failure::LiveFailed { part: live.part });
                return self.answer(Answer::Taken);
            }
            WishAnswer::Heard { .. } | WishAnswer::HeardTimed { .. } | WishAnswer::Placed(_) => {
                return self.answer(Answer::Ignored(Ignored::WrongKind));
            }
        };
        self.work.live = None;
        let read = self
            .work
            .readings
            .get(&live.part)
            .map_or(Samples(0), |reading| reading.1);
        let code = self.durable.language_of(live.part);
        let checked = self.check_text(code, text, read);
        match (checked, self.work.readings.get_mut(&live.part)) {
            (Ok(()), Some((reading, _))) => {
                let (settled, moving) = reading.read(text);
                self.live(LiveWords {
                    part: live.part,
                    settled,
                    moving,
                });
            }
            (Ok(()), None) | (Err(_), _) => self.failure(Failure::LiveFailed { part: live.part }),
        }
        self.answer(Answer::Taken);
    }

    /// A placement: taken as a whole or refused as a whole.
    fn on_placed(&mut self, answer: &WishAnswer) {
        let Some(place) = self.work.place.take() else {
            return;
        };
        let proposal = match answer {
            WishAnswer::Placed(proposal) => proposal,
            WishAnswer::Failed(_) => {
                self.placement_failed(Failure::PlacementFailed { wish: place.wish });
                return self.answer(Answer::Taken);
            }
            WishAnswer::Heard { .. } | WishAnswer::HeardTimed { .. } | WishAnswer::Live { .. } => {
                self.work.place = Some(place);
                return self.answer(Answer::Ignored(Ignored::WrongKind));
            }
        };
        if place.owner_revision != self.durable.owner_revision {
            self.failure(Failure::PlacementRefused {
                why: PlacementFault::Stale,
            });
            self.work.place_needed = true;
            return self.answer(Answer::Taken);
        }
        self.take_placement(proposal, &place.known);
        self.answer(Answer::Taken);
    }

    /// A placement refused as a whole. The placer is asked once more, told why; if that one is
    /// refused too, the words stay "not placed" until the next phrase or change.
    fn placement_refused(&mut self, why: crate::model::outcome::PlacementFault) {
        self.placement_failed(Failure::PlacementRefused { why });
        if !self.work.refusal_retried {
            self.work.refusal_retried = true;
            self.work.place_refused = Some(why);
            self.work.place_needed = true;
            return;
        }
        self.leave_not_placed(why);
    }

    /// After a second refusal: every word no item holds is put "not placed" by the core itself,
    /// built from spans like every item, and the reason is an event. No host can overlook them.
    fn leave_not_placed(&mut self, why: crate::model::outcome::PlacementFault) {
        let changes: Vec<Change> = self
            .durable
            .board
            .left_out_items()
            .into_iter()
            .map(Change::Added)
            .collect();
        if changes.is_empty() {
            return;
        }
        let revision = self.durable.placement_revision.next();
        self.emit(EventKind::Placed(Placement { revision, changes }));
        self.emit(EventKind::LeftNotPlaced { why });
    }

    /// Checks a placement and, when it passes, emits its changes.
    fn take_placement(&mut self, proposal: &Proposal, known: &BTreeSet<Source>) {
        let (layout, limits) = (self.settings.layout(), self.settings.limits());
        let settings = &*self.settings;
        let context = PlaceContext {
            layout,
            limits,
            known,
            settings,
        };
        let validated = match validate(&self.durable.board, proposal, context) {
            Ok(validated) => validated,
            Err(why) => return self.placement_refused(why),
        };
        self.work.last_place_failed = false;
        self.work.refusal_retried = false;
        if validated.uncovered > 0 {
            self.failure(Failure::WordsNotCovered {
                count: validated.uncovered,
            });
        }
        let changes = self.durable.board.items.changes_to(&validated.items);
        if changes.is_empty() {
            return;
        }
        let revision = self.durable.placement_revision.next();
        self.emit(EventKind::Placed(Placement { revision, changes }));
    }
}
