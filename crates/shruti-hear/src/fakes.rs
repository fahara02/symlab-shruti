//! Test doubles: a recogniser and a placer that answer from a script, and take the time they are
//! told on a [`FakeClock`]. They keep the contract of [`Recognise`] and [`Place`], so a host can
//! test its own wiring without a model.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use shruti_core::{Dictation, DurationMs, PlaceWish, Proposal, Spoken, WishFailed};

use crate::clock::FakeClock;
use crate::place::Place;
use crate::recognise::{HearFailure, Heard, Recognise, Request, refuse_empty};

/// One scripted answer and the time it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scripted {
    /// The answer.
    pub answer: Result<Heard, HearFailure>,
    /// How long hearing takes. Longer than the budget: the clock moves by the budget and the
    /// answer is [`HearFailure::TimedOut`].
    pub takes: DurationMs,
}

impl Scripted {
    /// Hears this text at once, with no confidence.
    #[must_use]
    pub fn text(text: &str) -> Scripted {
        Scripted {
            answer: Ok(Heard {
                text: Spoken::new(text.to_owned()),
                confidence: None,
            }),
            takes: DurationMs(0),
        }
    }

    /// Fails at once.
    #[must_use]
    pub const fn failure(failure: HearFailure) -> Scripted {
        Scripted {
            answer: Err(failure),
            takes: DurationMs(0),
        }
    }

    /// The same answer, taking this long.
    #[must_use]
    pub fn taking(self, takes: DurationMs) -> Scripted {
        Scripted { takes, ..self }
    }
}

/// What a scripted recogniser was asked, without the sound or the words themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Samples in the clip.
    pub samples: usize,
    /// The language's code.
    pub language: String,
    /// Words in the word list.
    pub words: usize,
    /// The budget it was given.
    pub budget: DurationMs,
}

/// A recogniser that answers from a script, one entry per non-empty clip; when the script is
/// used up it repeats its last answer (or fails as unavailable if it had none).
#[derive(Debug, Default)]
pub struct ScriptedRecogniser {
    script: VecDeque<Scripted>,
    last: Option<Scripted>,
    clock: Option<FakeClock>,
    asked: Vec<Asked>,
    calls: Arc<AtomicU64>,
}

impl ScriptedRecogniser {
    /// A recogniser that answers these, in order.
    #[must_use]
    pub fn new(script: Vec<Scripted>) -> ScriptedRecogniser {
        ScriptedRecogniser {
            script: script.into(),
            ..ScriptedRecogniser::default()
        }
    }

    /// Takes its time on this clock.
    #[must_use]
    pub fn on(self, clock: &FakeClock) -> ScriptedRecogniser {
        ScriptedRecogniser {
            clock: Some(clock.clone()),
            ..self
        }
    }

    /// What it was asked, in order.
    #[must_use]
    pub fn asked(&self) -> &[Asked] {
        &self.asked
    }

    /// A counter of its calls that stays readable after the recogniser was handed over.
    #[must_use]
    pub fn calls(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.calls)
    }

    /// The next scripted answer.
    fn next(&mut self) -> Scripted {
        if let Some(next) = self.script.pop_front() {
            self.last = Some(next.clone());
            return next;
        }
        self.last
            .clone()
            .unwrap_or(Scripted::failure(HearFailure::Unavailable))
    }

    /// Moves the clock by the time taken, at most the budget.
    fn spend(&self, takes: DurationMs, budget: DurationMs) {
        if let Some(clock) = &self.clock {
            clock.advance(DurationMs(takes.0.min(budget.0)));
        }
    }
}

impl Recognise for ScriptedRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        let _calls = self.calls.fetch_add(1, Ordering::SeqCst);
        refuse_empty(request)?;
        self.asked.push(Asked {
            samples: request.sound.len(),
            language: request.language.to_owned(),
            words: request.words.len(),
            budget: request.budget,
        });
        let next = self.next();
        self.spend(next.takes, request.budget);
        if next.takes > request.budget {
            return Err(HearFailure::TimedOut);
        }
        next.answer
    }
}

/// A placer that answers from a script; when the script is used up it fails as unavailable.
#[derive(Debug, Default)]
pub struct ScriptedPlace {
    script: VecDeque<Result<Proposal, WishFailed>>,
}

impl ScriptedPlace {
    /// A placer that answers these, in order.
    #[must_use]
    pub fn new(script: Vec<Result<Proposal, WishFailed>>) -> ScriptedPlace {
        ScriptedPlace {
            script: script.into(),
        }
    }
}

impl Place for ScriptedPlace {
    fn propose(
        &mut self,
        _dictation: &Dictation,
        _wish: &PlaceWish,
        _left: DurationMs,
    ) -> Result<Proposal, WishFailed> {
        self.script
            .pop_front()
            .unwrap_or(Err(WishFailed::Unavailable))
    }
}
