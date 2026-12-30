//! Committing in the order spoken (guarantee 6): a part's ending becomes an event only when
//! every part before it has one. A part that never arrives is reported, with the samples where
//! it would have been, once later parts are known and the wait is over; a part held for a
//! replaced speaker (`Command::Reserve`) only once its hold has ended. Then live words, the
//! next placement and the end of the dictation.

use std::collections::BTreeSet;

use crate::base::units::{DurationMs, PartNo, QuestionId, SampleOffset, Samples};
use crate::dictation::stepper::Stepper;
use crate::dictation::trailing::disputes_left;
use crate::dictation::work::{LiveAsk, PlaceAsk, Resolution};
use crate::model::event::EventKind;
use crate::model::phrase::Missing;
use crate::model::question::Question;
use crate::model::unmade::UnmadeChange;
use crate::model::wish::{LiveWish, PlaceWish, Wish};
use crate::recognition::compare::Dispute;
use crate::recognition::live::LiveReading;

impl Stepper<'_> {
    /// Commits every part whose turn has come.
    pub fn commit_in_order(&mut self) {
        let bound = self.settings.limits().open_parts_max.saturating_add(1);
        for _ in 0..bound {
            let next = self.durable.next_commit;
            if let Some(resolution) = self.work.done.remove(&next) {
                self.commit_resolution(next, resolution);
            } else if self.is_missing(next) {
                let last = self.missing_run_end(next);
                let missing = Missing {
                    part: next,
                    last,
                    from: self.durable.last_end,
                    to: self.next_known_start(last),
                };
                self.emit(EventKind::Missing(missing));
            } else {
                break;
            }
            self.work.missing_since = None;
        }
    }

    /// Emits a part's ending and, for a phrase, its questions.
    fn commit_resolution(&mut self, part: PartNo, resolution: Resolution) {
        match resolution {
            Resolution::Heard(phrase, disputes) => self.commit_phrase(part, phrase, disputes),
            Resolution::NotHeard(not_heard) => self.emit(EventKind::NotHeard(not_heard)),
            Resolution::Discarded => self.emit(EventKind::Discarded { part }),
        }
    }

    /// Emits a phrase and its questions; a phrase that is a spoken command does what it says.
    fn commit_phrase(
        &mut self,
        part: PartNo,
        mut phrase: Box<crate::model::phrase::Phrase>,
        disputes: Vec<Dispute>,
    ) {
        let mut unmade = None;
        match self.change_verdict(&phrase, !disputes.is_empty()) {
            Some((_, Ok(action))) => {
                self.emit(EventKind::Phrase(phrase));
                return self.obey(part, action);
            }
            Some((command, Err(reason))) => {
                unmade = Some(UnmadeChange {
                    part,
                    command,
                    reason,
                });
            }
            None => {
                if let Some(action) = self.voice_action(&phrase, !disputes.is_empty()) {
                    self.emit(EventKind::Phrase(phrase));
                    return self.obey(part, action);
                }
            }
        }
        let trailing = self.trailing_action(&phrase, &disputes);
        let disputes = disputes_left(trailing, disputes);
        let has_words = !phrase.text.as_str().trim().is_empty();
        let asked = u64::from(self.durable.board.questions_asked);
        let room = self.settings.limits().questions_max.saturating_sub(asked);
        let count = u64::try_from(disputes.len()).unwrap_or(u64::MAX);
        phrase.doubt.unasked = count > room;
        self.emit(EventKind::Phrase(phrase));
        self.ask_disputes(part, disputes);
        if let Some(change) = unmade {
            self.emit(EventKind::NotCarriedOut(change));
        }
        if let Some(found) = trailing {
            self.obey_trailing(part, found);
        }
        self.work.place_needed |= has_words;
        self.work.refusal_retried &= !has_words;
    }

    /// Raises a question for each dispute, within the limit of questions.
    fn ask_disputes(&mut self, part: PartNo, disputes: Vec<Dispute>) {
        let limit = self.settings.limits().questions_max;
        for dispute in disputes {
            let asked = self.durable.board.questions_asked;
            if u64::from(asked) >= limit {
                break;
            }
            let options = vec![self.words_of(part, dispute.words), dispute.second];
            let id = QuestionId(asked);
            let question = Question {
                id,
                kind: dispute.kind,
                part,
                words: dispute.words,
                options,
                recommended: dispute.recommended,
            };
            self.emit(EventKind::Asked(question));
        }
    }

    /// The text of words of a committed phrase.
    fn words_of(
        &self,
        part: PartNo,
        words: crate::model::words::WordRange,
    ) -> crate::base::spoken::Spoken {
        let span = crate::model::words::Span {
            source: crate::model::words::Source::Part(part),
            words,
        };
        let text = self
            .durable
            .board
            .sources
            .text_of(&[span])
            .unwrap_or_default();
        crate::base::spoken::Spoken::new(text)
    }

    /// True when the part never arrived and its wait is over.
    fn is_missing(&mut self, part: PartNo) -> bool {
        let held = self.work.is_reserved(part);
        if held || self.work.sound.get(part).is_some() || self.work.is_in_hand(part) {
            return false;
        }
        let later_seen = self.work.highest_seen.is_some_and(|highest| highest > part);
        let stop_counts = self
            .durable
            .stopping
            .is_some_and(|next_part| next_part > part);
        if !later_seen && !stop_counts {
            return false;
        }
        let wait = DurationMs(self.settings.limits().part_wait_ms);
        match self.work.missing_since {
            Some((waited, since)) if waited == part => since.after(wait).has_come(self.now),
            Some(_) | None => {
                self.work.missing_since = Some((part, self.now));
                wait.0 == 0
            }
        }
    }

    /// The last part of a run of missing parts that starts at `first`: the run ends before the
    /// first part known again, or at the last part the dictation can still expect.
    fn missing_run_end(&self, first: PartNo) -> PartNo {
        let open_max = u32::try_from(self.settings.limits().open_parts_max).unwrap_or(u32::MAX);
        let mut last = first;
        for _ in 0..open_max {
            let next = last.next();
            let known = self.work.sound.get(next).is_some() || self.work.is_in_hand(next);
            let later_seen = self.work.highest_seen.is_some_and(|high| high > next);
            let stop_counts = self.durable.stopping.is_some_and(|stop| stop > next);
            if known || self.work.is_reserved(next) || !(later_seen || stop_counts) {
                break;
            }
            last = next;
        }
        last
    }

    /// The first sample of the nearest known part after `part`.
    fn next_known_start(&self, part: PartNo) -> Option<SampleOffset> {
        let held = self
            .work
            .sound
            .parts_held()
            .into_iter()
            .filter(|held| *held > part);
        let held = held.filter_map(|held| self.work.sound.get(held).map(|slot| slot.start));
        let heard = self
            .work
            .hearings
            .range(part.next()..)
            .map(|(_, work)| work.start);
        let done =
            self.work
                .done
                .range(part.next()..)
                .filter_map(|(_, resolution)| match resolution {
                    Resolution::Heard(phrase, _) => Some(phrase.start),
                    Resolution::NotHeard(not_heard) => Some(not_heard.start),
                    Resolution::Discarded => None,
                });
        held.chain(heard).chain(done).min()
    }

    /// Asks for live words of the first open part with enough new sound.
    pub fn ask_live(&mut self) {
        if !self.settings.live_words() || self.work.live.is_some() || self.durable.paused {
            return;
        }
        let (first, every) = self.live_thresholds();
        let readings = &self.work.readings;
        let open = self.work.sound.held().filter(|slot| slot.length.is_none());
        let due = open.filter_map(|slot| {
            let part = slot.part?;
            let sound = slot.contiguous();
            let read = readings.get(&part).map_or(Samples(0), |reading| reading.1);
            let due = if read.0 == 0 { first } else { read.plus(every) };
            (sound >= due && sound > read).then_some((part, sound))
        });
        let due = due.min_by_key(|(part, _)| *part);
        if let Some((part, sound)) = due {
            self.read_live(part, sound);
        }
    }

    /// The sound before the first reading, and between readings.
    fn live_thresholds(&self) -> (Samples, Samples) {
        let (limits, rate) = (self.settings.limits(), self.settings.sample_rate());
        (
            rate.samples_in(DurationMs(limits.live_first_ms)),
            rate.samples_in(DurationMs(limits.live_every_ms)),
        )
    }

    /// Makes the wish to read a part's live words up to `sound`.
    fn read_live(&mut self, part: PartNo, sound: Samples) {
        let id = self.wish_id();
        let until = self
            .now
            .after(DurationMs(self.settings.limits().live_budget_ms));
        let clip = self.work.sound.clip(part, sound);
        let reading = self
            .work
            .readings
            .entry(part)
            .or_insert_with(|| (LiveReading::default(), Samples(0)));
        reading.1 = sound;
        self.work.live = Some(LiveAsk {
            wish: id,
            part,
            until,
        });
        let language = self.durable.language_of(part).to_owned();
        let sample_rate = self.settings.sample_rate();
        self.wish(Wish::ReadLive(LiveWish {
            id,
            part,
            language,
            sound: clip,
            sample_rate,
            until,
        }));
    }

    /// Asks for a placement when something changed and none is under way.
    pub fn ask_placement(&mut self) {
        if !self.settings.placement() || self.work.place.is_some() || !self.work.place_needed {
            return;
        }
        self.work.place_needed = false;
        let id = self.wish_id();
        let until = self
            .now
            .after(DurationMs(self.settings.limits().place_budget_ms));
        let owner_revision = self.durable.owner_revision;
        let known: BTreeSet<_> = self
            .durable
            .board
            .sources
            .iter()
            .map(|(source, _)| *source)
            .collect();
        self.work.place = Some(PlaceAsk {
            wish: id,
            owner_revision,
            until,
            known,
        });
        let refused = self.work.place_refused.take();
        self.wish(Wish::Place(PlaceWish {
            id,
            owner_revision,
            until,
            refused,
        }));
    }

    /// Ends the dictation once it stopped and every part, hearing and placement is done.
    pub fn finish_if_done(&mut self) {
        let Some(next_part) = self.durable.stopping else {
            return;
        };
        let parts_done = self.durable.next_commit >= next_part;
        let work_done = self.work.hearings.is_empty() && self.work.done.is_empty();
        let placing =
            self.work.place.is_some() || (self.work.place_needed && self.settings.placement());
        if !parts_done || !work_done || placing {
            return;
        }
        if let Some(live) = self.work.live.take() {
            self.wish(Wish::Forget(live.wish));
        }
        let phrases = self.durable.phrases_written;
        let revision = self.durable.placement_revision;
        self.emit(EventKind::Finished { phrases, revision });
    }
}
