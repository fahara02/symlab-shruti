//! What the dictation does by itself after every command: give up on wishes whose time came,
//! start hearing parts that are complete or waited for long enough, ask recognisers within the
//! limit of parallel hearings, and resolve hearings that are done.

use std::sync::Arc;

use crate::base::spoken::Spoken;
use crate::base::units::{DurationMs, PartNo, RecogniserNo, SampleOffset, Samples};
use crate::dictation::stepper::Stepper;
use crate::dictation::work::{PartHearing, Resolution};
use crate::model::defaults::WORD_LIST_MAX;
use crate::model::language::Language;
use crate::model::outcome::Failure;
use crate::model::phrase::{Doubt, Gap, NotHeard, NotHeardReason, Phrase, Stretch};
use crate::model::script::Script;
use crate::model::settings::Settings;
use crate::model::wish::{HearWish, Wish};
use crate::recognition::compare::{Dispute, disputes, recommend};
use crate::recognition::heading::{near_heading, second_settles};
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
        let _reading = self.work.readings.remove(&part);
        if let Some(resolution) = self.nothing_to_hear((part, start, length), &gaps) {
            self.work.sound.release(part);
            let _previous = self.work.done.insert(part, resolution);
            return;
        }
        let language = self.durable.language_of(part).to_owned();
        let voiced = self.work.sound.get(part).is_none_or(|slot| slot.voiced);
        if let Some(resolution) = self.too_short((part, start, length), &language, &gaps) {
            self.work.sound.release(part);
            let _previous = self.work.done.insert(part, resolution);
            return;
        }
        let hearing = self.new_hearing(&language, length);
        let work = PartHearing {
            hearing,
            clip,
            start,
            length,
            gaps,
            language,
            switched: false,
            voiced,
        };
        let _previous = self.work.hearings.insert(part, work);
    }

    /// How a part too short for every recogniser of its language ends: as silence
    /// (`Unvoiced`) when the host heard no voice in it, else not understood (`TooShort`), so
    /// that a short word such as a "no" never vanishes unseen. `None` when some recogniser
    /// takes it, or when the language has no recogniser at all (that part ends as
    /// `NoRecogniser`).
    fn too_short(
        &self,
        (part, start, length): (PartNo, SampleOffset, Samples),
        language: &str,
        gaps: &[Gap],
    ) -> Option<Resolution> {
        let serving = self.settings.recognisers_for(language);
        if serving.is_empty() || !self.candidates(language, length).is_empty() {
            return None;
        }
        let voiced = self.work.sound.get(part).is_none_or(|slot| slot.voiced);
        Some(Resolution::NotHeard(NotHeard {
            part,
            start,
            length,
            reason: if voiced {
                NotHeardReason::TooShort
            } else {
                NotHeardReason::Unvoiced
            },
            gaps: gaps.to_vec(),
        }))
    }

    /// The recognisers of a language, in order, that take a part `length` long.
    pub(crate) fn candidates(&self, language: &str, length: Samples) -> Vec<RecogniserNo> {
        let duration = self.settings.sample_rate().duration_of(length);
        let serving = self.settings.recognisers_for(language).into_iter();
        let takes = |number: &RecogniserNo| {
            let recogniser = self.settings.recogniser(*number);
            recogniser.is_some_and(|recogniser| recogniser.takes(duration))
        };
        serving.filter(takes).collect()
    }

    /// How a part ends without a hearing: discarded when empty, not heard when no sound came or
    /// too many gaps; `None` when it is to be heard.
    fn nothing_to_hear(
        &self,
        (part, start, length): (PartNo, SampleOffset, Samples),
        gaps: &[Gap],
    ) -> Option<Resolution> {
        let arrived = self
            .work
            .sound
            .get(part)
            .map_or(0, |slot| slot.covered.end());
        let gap_count = u64::try_from(gaps.len()).unwrap_or(u64::MAX);
        if length.0 == 0 {
            return Some(Resolution::Discarded);
        }
        if arrived != 0 && gap_count <= self.settings.limits().part_gaps_max {
            return None;
        }
        let reason = NotHeardReason::TooManyGaps;
        let gaps = gaps.to_vec();
        Some(Resolution::NotHeard(NotHeard {
            part,
            start,
            length,
            reason,
            gaps,
        }))
    }

    /// Asks a third recogniser about every part whose two hearings differ in a decisive word,
    /// when the settings want it and the part's budget allows. The part's sound is still held.
    pub fn escalate_disputes(&mut self) {
        if !self.settings.third_hearing() {
            return;
        }
        let now = self.now;
        let settings = Arc::clone(&self.settings);
        let disputed = self
            .work
            .hearings
            .values_mut()
            .filter(|work| work.hearing.can_escalate(now))
            .filter(|work| has_dispute(work, &settings));
        disputed.for_each(|work| {
            let _escalated = work.hearing.escalate(now);
        });
    }

    /// A hearing by the recognisers of a language that take a part `length` long, within the
    /// part's budget.
    pub(crate) fn new_hearing(&self, language: &str, length: Samples) -> Hearing {
        let candidates = self.candidates(language, length);
        let wanted = if self.settings.second_hearing() { 2 } else { 1 };
        let budget = DurationMs(self.settings.limits().part_budget_ms);
        Hearing::new(candidates, wanted, self.now.after(budget))
    }

    /// Asks recognisers for parts in spoken order, within the limit of parallel hearings.
    pub fn ask_recognisers(&mut self) {
        let limit = usize::try_from(self.settings.limits().parallel_hearings_max).unwrap_or(1);
        let hearings = self.work.hearings.values();
        // A hearing that heard nothing is done: its asks still awaited are forgotten when it is
        // finished, and take no room from the parts after it.
        let open = hearings.filter(|work| !work.hearing.is_silent());
        let waiting: usize = open.map(|work| work.hearing.waiting_count()).sum();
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
        let Some(recogniser) = work
            .hearing
            .peek_next()
            .filter(|_| work.hearing.asks_due(self.now) > 0)
        else {
            return false;
        };
        let budget = self
            .settings
            .recogniser(recogniser)
            .map(|r| r.answer_budget());
        let until = self.now.after(budget.unwrap_or_default());
        let second = work.hearing.wants_second() && work.hearing.in_hand() > 0;
        let words = self.hearing_words(work);
        let wish = self.wish_id();
        let Some(work) = self.work.hearings.get_mut(&part) else {
            return false;
        };
        let Some(asked) = work.hearing.ask_next(wish, until) else {
            return false;
        };
        self.step.wishes.push(Wish::Hear(HearWish {
            id: wish,
            part,
            recogniser: asked,
            language: work.language.clone(),
            words,
            sound: work.clip.clone(),
            sample_rate: self.settings.sample_rate(),
            until,
            request_key: request_key(part, asked, (&work.language, &work.clip)),
            second,
            voiced: work.voiced,
        }));
        true
    }

    /// The word list of a part's hearing; none for a part the client heard no voice in: a list
    /// on silence is how a recogniser comes to "hear" its terms there.
    fn hearing_words(&self, work: &PartHearing) -> Arc<[String]> {
        if work.voiced {
            self.words_for(&work.language)
        } else {
            Arc::default()
        }
    }

    /// The word list of a hearing: the language's, and the words of the field the cursor stands
    /// in that are written in the language's scripts. Within `word_list_max`, the field's words
    /// are kept and the language's fill the rest.
    fn words_for(&self, code: &str) -> Arc<[String]> {
        let Some(language) = self.settings.language(code) else {
            return Arc::default();
        };
        let own = language.words();
        let layout = self.settings.layout();
        let field_words = self
            .durable
            .focus
            .field
            .as_ref()
            .map(|f| layout.words_of(f));
        let mut extra: Vec<&String> = Vec::new();
        for word in field_words.unwrap_or(&[]) {
            if fits_scripts(word, language) && !own.contains(word) && !extra.contains(&word) {
                extra.push(word);
            }
        }
        if extra.is_empty() {
            return own;
        }
        let max = usize::try_from(WORD_LIST_MAX.default).unwrap_or(usize::MAX);
        let extra_kept = extra.len().min(max);
        let own_kept = own.iter().take(max.saturating_sub(extra_kept));
        own_kept
            .chain(extra.into_iter().take(max))
            .cloned()
            .collect()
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
            let forgotten = work.hearing.waiting_wishes().into_iter();
            forgotten.for_each(|wish| self.wish(Wish::Forget(wish)));
            let resolution = match work.hearing.outcome() {
                Ok(heard) if heard.text.as_str().is_empty() => {
                    let reason = empty_answer(work.voiced);
                    not_heard(part, work, reason)
                }
                Ok(heard) => self.phrase_of(part, &work, heard),
                Err(reason) => not_heard(part, work, reason),
            };
            let _previous = self.work.done.insert(part, resolution);
        }
    }

    /// The phrase of a heard part, with the disputes of its two hearings and, for a heading
    /// misheard, its question. A second hearing that wrote the heading's name exactly is chosen.
    fn phrase_of(&self, part: PartNo, work: &PartHearing, heard: Heard) -> Resolution {
        let low = self.settings.low_confidence();
        let language = self.settings.language(&work.language);
        let heard = self.settle_heading(heard, language);
        let (found, disputed) = self.questions_of(&heard, language);
        let fallback = self.settings.recogniser(heard.recogniser);
        let doubt = Doubt {
            provisional: heard.provisional || fallback.is_some_and(|r| r.is_fallback()),
            low_confidence: heard.confidence.is_some_and(|value| value < low),
            unchecked: work.hearing.wants_second() && heard.second.is_none(),
            disputed,
            unasked: false,
        };
        let times = times_on_clock(work, &heard.times, self.settings.sample_rate());
        let phrase = Phrase {
            part,
            start: work.start,
            length: work.length,
            text: match language {
                Some(language) => Spoken::new(language.with_digits(heard.text.as_str())),
                None => heard.text,
            },
            language: work.language.clone(),
            recogniser: heard.recogniser,
            confidence: heard.confidence,
            doubt,
            gaps: gaps_of(work),
            times,
            from_unvoiced: !work.voiced,
        };
        Resolution::Heard(Box::new(phrase), found)
    }
}

impl Stepper<'_> {
    /// The questions a phrase raises: where its two hearings differ in a decisive word, else a
    /// heading misheard; and whether the hearings differ.
    fn questions_of(&self, heard: &Heard, language: Option<&Language>) -> (Vec<Dispute>, bool) {
        let mut found = match (&heard.second, language) {
            (Some(second), Some(language)) => {
                let found = disputes(heard.text.as_str(), second.as_str(), language);
                with_recommendations(found, heard, language)
            }
            (Some(_) | None, _) => Vec::new(),
        };
        let disputed = !found.is_empty();
        let layout = self.settings.layout();
        found.extend(language.and_then(|language| {
            near_heading(heard.text.as_str(), language, layout).filter(|_| !disputed)
        }));
        (found, disputed)
    }

    /// The hearing with the second hearing's answer chosen when the first is close to a field's
    /// spoken name and the second wrote that name exactly; unchanged otherwise.
    fn settle_heading(&self, heard: Heard, language: Option<&Language>) -> Heard {
        let layout = self.settings.layout();
        let settles = match (&heard.second, language) {
            (Some(second), Some(language)) => {
                second_settles(heard.text.as_str(), second.as_str(), language, layout)
            }
            (Some(_) | None, _) => false,
        };
        if settles {
            heard.second_chosen()
        } else {
            heard
        }
    }
}

/// How a part a recogniser answered with empty text ends: not understood when the client heard
/// a voice in it (or did not say), else silence. Neither is a phrase.
const fn empty_answer(voiced: bool) -> NotHeardReason {
    if voiced {
        NotHeardReason::EmptyAnswer
    } else {
        NotHeardReason::Unvoiced
    }
}

/// A part whose hearing ended without a phrase.
fn not_heard(part: PartNo, work: PartHearing, reason: NotHeardReason) -> Resolution {
    Resolution::NotHeard(NotHeard {
        part,
        start: work.start,
        length: work.length,
        reason,
        gaps: work.gaps,
    })
}

/// True when the two hearings in hand differ in a decisive word.
fn has_dispute(work: &PartHearing, settings: &Settings) -> bool {
    let Ok(heard) = work.hearing.outcome() else {
        return false;
    };
    let language = settings.language(&work.language);
    match (&heard.second, language) {
        (Some(second), Some(language)) => {
            !disputes(heard.text.as_str(), second.as_str(), language).is_empty()
        }
        (Some(_) | None, _) => false,
    }
}

/// The disputes with the option a third hearing agrees on, when one came.
fn with_recommendations(found: Vec<Dispute>, heard: &Heard, language: &Language) -> Vec<Dispute> {
    let Some(third) = &heard.third else {
        return found;
    };
    let first = heard.text.as_str();
    let recommended = |dispute: Dispute| Dispute {
        recommended: recommend(first, &dispute, third.as_str(), language),
        ..dispute
    };
    found.into_iter().map(recommended).collect()
}

/// True when every letter of a word is in a script the language allows.
fn fits_scripts(word: &str, language: &Language) -> bool {
    word.chars()
        .filter_map(Script::of)
        .all(|script| language.allows(script))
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
