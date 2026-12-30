//! The host's side of a dictation, done for it: the driver owns a `Dictation`, gives every command
//! the clock's moment, does the wishes with the injected recognisers and placer, answers them,
//! and sends a tick when a deadline falls due. A world's live pass ([`Listen`]) is given the
//! sound of each frame the dictation took and the cuts, and live words are read from it.
//!
//! It is synchronous and single-threaded: a wish is done inside the call that produced it, one
//! after another, so a test with a [`crate::FakeClock`] runs the same way every time. A runner
//! that hears on threads of its own, so that sound keeps coming while a part is heard, is planned
//! as a separate type; it will keep this one's answers and order of commands.

use std::collections::{BTreeMap, VecDeque};

use shruti_core::{
    Command, Dictation, DurationMs, Event, HearWish, InternalFault, LiveWish, PlaceWish, Samples,
    Settings, Spoken, Step, TimeMs, Wish, WishAnswer, WishFailed, WishId, WordTime,
};

use crate::clock::Clock;
use crate::listen::{self, Listen};
use crate::place::Place;
use crate::recognise::{HearFailure, HearUnvoiced, HeardTimed, Recognise, Request};

/// The most wishes one call does. A step can bring new wishes (the next recogniser, a placement),
/// so the work of one call is bounded here; what is left waits for the next call.
pub const WISHES_PER_CALL_MAX: usize = 256;

/// Everything outside the dictation that the driver uses.
#[non_exhaustive]
pub struct World {
    /// Recognisers by the name the settings give them.
    pub recognisers: BTreeMap<String, Box<dyn Recognise + Send>>,
    /// The recogniser that reads live words; `None`: live-word wishes fail as unavailable.
    pub live: Option<Box<dyn Recognise + Send>>,
    /// A live pass fed with sound as it arrives (a streaming recogniser); when set, live words
    /// are read from it rather than from `live`.
    pub listen: Option<Box<dyn Listen>>,
    /// The placer; `None`: placement wishes fail as unavailable.
    pub place: Option<Box<dyn Place + Send>>,
    /// The clock.
    pub clock: Box<dyn Clock + Send>,
    /// Whether a part the client heard no voice in is sent to a recogniser (always with no
    /// word list), or answered with empty text at once: it then ends as silence.
    pub hear_unvoiced: HearUnvoiced,
}

impl World {
    /// A world with these recognisers and this clock, no reader of live words and no placer;
    /// set `live` and `place` after if the dictation has them.
    #[must_use]
    pub fn new(
        recognisers: BTreeMap<String, Box<dyn Recognise + Send>>,
        clock: Box<dyn Clock + Send>,
    ) -> World {
        World {
            recognisers,
            live: None,
            listen: None,
            place: None,
            clock,
            hear_unvoiced: HearUnvoiced::Ask,
        }
    }
}

/// Drives one dictation.
pub struct Driver {
    dictation: Dictation,
    world: World,
    waiting: VecDeque<Wish>,
    next_deadline: Option<TimeMs>,
}

impl Driver {
    /// Starts a dictation now, and does the wishes of its first step.
    #[must_use]
    pub fn start(settings: Settings, world: World) -> (Driver, Vec<Step>) {
        let (dictation, step) = Dictation::start(settings, world.clock.now());
        Driver::with_first_step(dictation, step, world)
    }

    /// Rebuilds a dictation from its events now, and does the wishes of the rebuild.
    ///
    /// # Errors
    ///
    /// The internal fault the rebuild found.
    pub fn rebuild(events: Vec<Event>, world: World) -> Result<(Driver, Vec<Step>), InternalFault> {
        let (dictation, step) = Dictation::rebuild(events, world.clock.now())?;
        Ok(Driver::with_first_step(dictation, step, world))
    }

    /// Takes one command now; returns its step and the steps of the wishes it led to.
    pub fn command(&mut self, command: &Command) -> Vec<Step> {
        let step = self.dictation.step(self.world.clock.now(), command);
        if let Some(listener) = self.world.listen.as_deref_mut() {
            listen::follow(listener, &self.dictation, command, &step);
        }
        let mut steps = vec![step];
        self.take_wishes(&steps);
        self.do_wishes(&mut steps);
        self.engine_cuts(&steps);
        steps
    }

    /// Sends a tick when a deadline has come, and does the wishes still waiting.
    pub fn tick(&mut self) -> Vec<Step> {
        let now = self.world.clock.now();
        let mut steps = Vec::new();
        if self
            .next_deadline
            .is_some_and(|deadline| deadline.has_come(now))
        {
            steps.push(self.dictation.step(now, &Command::Tick));
            self.take_wishes(&steps);
        }
        self.do_wishes(&mut steps);
        self.engine_cuts(&steps);
        steps
    }

    /// When to call [`Driver::tick`] next; `None`: nothing waits for time.
    #[must_use]
    pub fn next_deadline(&self) -> Option<TimeMs> {
        self.next_deadline
    }

    /// Wishes not yet done (more than [`WISHES_PER_CALL_MAX`] came in one call).
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The dictation.
    #[must_use]
    pub fn dictation(&self) -> &Dictation {
        &self.dictation
    }

    /// Gives the world back, ending the driver.
    #[must_use]
    pub fn into_world(self) -> World {
        self.world
    }

    /// A driver around a fresh dictation and its first step.
    fn with_first_step(dictation: Dictation, step: Step, world: World) -> (Driver, Vec<Step>) {
        let mut driver = Driver {
            dictation,
            world,
            waiting: VecDeque::new(),
            next_deadline: None,
        };
        let mut steps = vec![step];
        driver.take_wishes(&steps);
        driver.do_wishes(&mut steps);
        (driver, steps)
    }

    /// Tells the live pass of the parts the engine cut.
    fn engine_cuts(&mut self, steps: &[Step]) {
        if let Some(listener) = self.world.listen.as_deref_mut() {
            listen::engine_cuts(listener, steps);
        }
    }

    /// Notes the deadline of the last step and queues its wishes; a forget drops a queued wish.
    fn take_wishes(&mut self, steps: &[Step]) {
        let Some(last) = steps.last() else {
            return;
        };
        self.next_deadline = last.next_deadline;
        for wish in &last.wishes {
            match wish {
                Wish::Forget(id) => self.waiting.retain(|queued| wish_id(queued) != Some(*id)),
                Wish::Hear(_) | Wish::ReadLive(_) | Wish::Place(_) => {
                    self.waiting.push_back(wish.clone());
                }
            }
        }
    }

    /// Does waiting wishes in order, each answer a step of its own, up to the limit per call.
    fn do_wishes(&mut self, steps: &mut Vec<Step>) {
        for _ in 0..WISHES_PER_CALL_MAX {
            let Some(wish) = self.waiting.pop_front() else {
                return;
            };
            let Some((id, answer)) = self.answer(&wish) else {
                continue;
            };
            let result = Command::Result { wish: id, answer };
            let step = self.dictation.step(self.world.clock.now(), &result);
            steps.push(step);
            self.take_wishes(steps);
        }
    }

    /// The answer to one wish; `None` when its time is over (the core gives it up by itself).
    fn answer(&mut self, wish: &Wish) -> Option<(WishId, WishAnswer)> {
        let now = self.world.clock.now();
        match wish {
            Wish::Hear(hear) => {
                budget(now, hear.until).map(|left| (hear.id, self.hear(hear, left)))
            }
            Wish::ReadLive(live) => {
                budget(now, live.until).map(|left| (live.id, self.read_live(live, left)))
            }
            Wish::Place(place) => {
                budget(now, place.until).map(|left| (place.id, self.place(place, left)))
            }
            Wish::Forget(_) => None,
        }
    }

    /// Hears a part with the recogniser the wish names; a part without a voice is answered
    /// with empty text, asking nobody, when the world skips such parts.
    fn hear(&mut self, wish: &HearWish, left: DurationMs) -> WishAnswer {
        if !wish.voiced && self.world.hear_unvoiced == HearUnvoiced::Skip {
            return WishAnswer::Heard {
                text: Spoken::new(String::new()),
                confidence: None,
                provisional: false,
            };
        }
        let settings = self.dictation.settings();
        let Some(name) = settings
            .recogniser(wish.recogniser)
            .map(|r| r.name().to_owned())
        else {
            return WishAnswer::Failed(WishFailed::Unavailable);
        };
        let Some(recogniser) = self.world.recognisers.get_mut(&name) else {
            return WishAnswer::Failed(WishFailed::Unavailable);
        };
        let request = Request {
            sound: wish.sound.samples(),
            sample_rate: wish.sample_rate,
            language: &wish.language,
            words: &wish.words,
            budget: left,
            part: Some(wish.part),
            voiced: wish.voiced,
            compressed: None,
        };
        match recogniser.hear_keyed(&request, wish.request_key) {
            Ok(timed) => heard_answer(timed, clip_ms(wish)),
            Err(failure) => WishAnswer::Failed(failure.wish_failed()),
        }
    }

    /// Reads live words from the live pass, or else with the live recogniser. Live wishes carry
    /// no word list.
    fn read_live(&mut self, wish: &LiveWish, left: DurationMs) -> WishAnswer {
        if let Some(listener) = self.world.listen.as_mut() {
            return listener
                .read(wish.part)
                .map_or_else(failed, |text| WishAnswer::Live { text });
        }
        let Some(recogniser) = self.world.live.as_mut() else {
            return WishAnswer::Failed(WishFailed::Unavailable);
        };
        let request = Request {
            sound: wish.sound.samples(),
            sample_rate: wish.sample_rate,
            language: &wish.language,
            words: &[],
            budget: left,
            part: None,
            voiced: true,
            compressed: None,
        };
        recogniser
            .hear(&request)
            .map_or_else(failed, |heard| WishAnswer::Live { text: heard.text })
    }

    /// Asks the placer for a proposal within the time left.
    fn place(&mut self, wish: &PlaceWish, left: DurationMs) -> WishAnswer {
        let Some(placer) = self.world.place.as_mut() else {
            return WishAnswer::Failed(WishFailed::Unavailable);
        };
        match placer.propose(&self.dictation, wish, left) {
            Ok(proposal) => WishAnswer::Placed(proposal),
            Err(failure) => WishAnswer::Failed(failure),
        }
    }
}

/// The id of a wish that has one of its own.
const fn wish_id(wish: &Wish) -> Option<WishId> {
    match wish {
        Wish::Hear(hear) => Some(hear.id),
        Wish::ReadLive(live) => Some(live.id),
        Wish::Place(place) => Some(place.id),
        Wish::Forget(_) => None,
    }
}

/// Time left until `until`; `None` once it has come.
fn budget(now: TimeMs, until: TimeMs) -> Option<DurationMs> {
    let left = until.0.checked_sub(now.0)?;
    (left > 0).then_some(DurationMs(left))
}

/// The length of a hearing wish's clip, in milliseconds.
fn clip_ms(wish: &HearWish) -> u64 {
    let samples = u64::try_from(wish.sound.samples().len()).unwrap_or(u64::MAX);
    wish.sample_rate.duration_of(Samples(samples)).0
}

/// What was heard as an answer: with its word times when they fit the text and the clip (times
/// a little past the clip's end are brought back to it), else without them, so that times a
/// recogniser counted differently never cost the text.
fn heard_answer(timed: HeardTimed, clip_ms: u64) -> WishAnswer {
    let HeardTimed {
        heard,
        times,
        provisional,
    } = timed;
    let last = u32::try_from(clip_ms).unwrap_or(u32::MAX);
    let times: Vec<WordTime> = times
        .into_iter()
        .map(|time| WordTime {
            start_ms: time.start_ms.min(last),
            end_ms: time.end_ms.min(last),
        })
        .collect();
    let words = heard.text.as_str().split_whitespace().count();
    let fits = !times.is_empty()
        && times.len() == words
        && times.iter().all(|time| time.start_ms <= time.end_ms)
        && times
            .windows(2)
            .all(|pair| matches!(pair, [one, next] if one.start_ms <= next.start_ms));
    if fits {
        WishAnswer::HeardTimed {
            text: heard.text,
            confidence: heard.confidence,
            times,
            provisional,
        }
    } else {
        WishAnswer::Heard {
            text: heard.text,
            confidence: heard.confidence,
            provisional,
        }
    }
}

/// A failure as an answer.
const fn failed(failure: HearFailure) -> WishAnswer {
    WishAnswer::Failed(failure.wish_failed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_what_is_left() {
        assert_eq!(budget(TimeMs(10), TimeMs(25)), Some(DurationMs(15)));
        assert_eq!(budget(TimeMs(25), TimeMs(25)), None);
        assert_eq!(budget(TimeMs(30), TimeMs(25)), None);
    }

    fn timed(text: &str, times: &[(u32, u32)]) -> HeardTimed {
        HeardTimed {
            heard: crate::recognise::Heard {
                text: shruti_core::Spoken::new(text.to_owned()),
                confidence: None,
            },
            times: times
                .iter()
                .map(|&(start_ms, end_ms)| WordTime { start_ms, end_ms })
                .collect(),
            provisional: false,
        }
    }

    // covers: REQ-HTTP-004
    #[test]
    fn word_times_pass_only_when_they_fit() {
        let fitting = heard_answer(timed("no water", &[(0, 300), (300, 1_200)]), 1_000);
        let WishAnswer::HeardTimed { times, .. } = fitting else {
            panic!("times that fit are passed on");
        };
        assert_eq!(times[1].end_ms, 1_000, "brought back inside the clip");
        let counted_otherwise = heard_answer(timed("no water seen", &[(0, 300)]), 1_000);
        assert!(matches!(counted_otherwise, WishAnswer::Heard { .. }));
        let backwards = heard_answer(timed("no water", &[(500, 600), (100, 200)]), 1_000);
        assert!(matches!(backwards, WishAnswer::Heard { .. }));
        let none = heard_answer(timed("no water", &[]), 1_000);
        assert!(matches!(none, WishAnswer::Heard { .. }));
    }
}
