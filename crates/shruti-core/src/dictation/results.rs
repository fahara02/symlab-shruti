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
use crate::model::words::Source;
use crate::placement::validate::{PlaceContext, validate};
use crate::recognition::check::{AnswerContext, check_answer};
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
            WishAnswer::Heard { text, confidence } => {
                self.judge_heard((part, recogniser), (text, *confidence, &[]))
            }
            WishAnswer::HeardTimed {
                text,
                confidence,
                times,
            } => self.judge_heard((part, recogniser), (text, *confidence, times)),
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

    /// The state an answer puts its ask in: heard when text and times pass the checks.
    fn judge_heard(
        &mut self,
        (part, recogniser): (PartNo, crate::base::units::RecogniserNo),
        (text, confidence, times): (&Spoken, Option<crate::base::units::Permille>, &[WordTime]),
    ) -> AskState {
        let checked = self
            .check_heard(part, text)
            .and_then(|()| self.check_times(part, text, times));
        match checked {
            Ok(()) => AskState::Heard {
                text: text.clone(),
                confidence,
                times: times.to_vec(),
            },
            Err(why) => {
                self.failure(Failure::AnswerRefused {
                    part,
                    recogniser,
                    why,
                });
                AskState::Failed
            }
        }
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

    /// Checks a recogniser's text against the part's language and length.
    fn check_heard(&self, part: PartNo, text: &Spoken) -> Result<(), AnswerFault> {
        let length = self
            .work
            .hearings
            .get(&part)
            .map_or(Samples(0), |work| work.length);
        self.check_text(part, text, length)
    }

    /// Checks text heard in a part whose sound so far is `length` long.
    fn check_text(&self, part: PartNo, text: &Spoken, length: Samples) -> Result<(), AnswerFault> {
        let code = self.durable.language_of(part);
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
        let checked = self.check_text(live.part, text, read);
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
