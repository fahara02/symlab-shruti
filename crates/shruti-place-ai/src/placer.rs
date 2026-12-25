//! The AI placer: asks a model where the heard words belong and turns its answer into a
//! proposal. The model only chooses: each value names heard words by their numbers in the
//! question, the spans are built from those numbers, and a value whose numbers or text do not
//! fit the heard words is dropped and counted (`crate::choose`). The core then checks the
//! proposal as a whole.

use std::time::{Duration, Instant};

use shruti_core::{Dictation, DurationMs, PlaceWish, Proposal, WishFailed};
use shruti_hear::Place;
use shruti_place::Description;

use crate::answer::choices;
use crate::choose::chosen;
use crate::failure::AiFailure;
use crate::question::{ModelQuestion, question};

/// Time a placement may take, unless set otherwise: below the core's default placement budget
/// (12 s), so a slow model is given up before the core gives up the wish.
pub const AI_BUDGET_DEFAULT_MS: u64 = 10_000;

/// A language model behind a provider's interface.
///
/// # Contract
///
/// It sends the question and returns the model's answer text, unread, by `deadline`. It asks
/// for the question's schema with the provider's structured output where there is one. It
/// never logs the question or the answer, and its failures name no heard word and no key.
pub trait Model {
    /// The model's answer to one question.
    ///
    /// # Errors
    ///
    /// Why no answer came.
    fn ask(&mut self, question: &ModelQuestion, deadline: Instant) -> Result<String, AiFailure>;
}

/// What the last placement made of the model's answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report {
    /// Values the model gave.
    pub values: u32,
    /// Values refused and dropped: numbers out of range, backwards, taken twice or held by an
    /// open question, or a text that is not the heard words the numbers name.
    pub dropped: u32,
    /// Why it failed, when it did.
    pub failure: Option<AiFailure>,
}

/// A placer that asks a model.
///
/// ```
/// use shruti_place_ai::{AiFailure, AiPlacer, Model, ModelQuestion};
/// struct Silent;
/// impl Model for Silent {
///     fn ask(&mut self, _: &ModelQuestion, _: std::time::Instant) -> Result<String, AiFailure> {
///         Err(AiFailure::Unavailable)
///     }
/// }
/// let placer = AiPlacer::new(shruti_place::Description::default(), Silent);
/// assert_eq!(placer.report().values, 0);
/// ```
#[derive(Debug)]
pub struct AiPlacer<M> {
    description: Description,
    model: M,
    budget: DurationMs,
    report: Report,
    dropped_total: u64,
}

impl<M: Model> AiPlacer<M> {
    /// A placer for the described fields that asks `model`.
    #[must_use]
    pub fn new(description: Description, model: M) -> AiPlacer<M> {
        AiPlacer {
            description,
            model,
            budget: DurationMs(AI_BUDGET_DEFAULT_MS),
            report: Report::default(),
            dropped_total: 0,
        }
    }

    /// The time one placement may take, connecting, sending and reading included. Keep it
    /// below the dictation's `place_budget_ms`.
    #[must_use]
    pub fn with_budget(self, budget: DurationMs) -> AiPlacer<M> {
        AiPlacer { budget, ..self }
    }

    /// What the last placement made of the model's answer.
    #[must_use]
    pub fn report(&self) -> Report {
        self.report
    }

    /// Values dropped since the placer was made, because they did not fit the heard words.
    #[must_use]
    pub fn dropped_total(&self) -> u64 {
        self.dropped_total
    }

    /// The model.
    #[must_use]
    pub fn model(&self) -> &M {
        &self.model
    }

    /// A proposal for the whole dictation, from the model's answer.
    ///
    /// # Errors
    ///
    /// Why the model gave no usable answer.
    pub fn place(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
    ) -> Result<Proposal, AiFailure> {
        self.place_within(dictation, wish, self.budget)
    }

    /// A proposal, asking the model for no longer than `budget`.
    fn place_within(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
        budget: DurationMs,
    ) -> Result<Proposal, AiFailure> {
        self.report = Report::default();
        let result = self.ask_and_choose(dictation, wish, budget);
        if let Err(failure) = result {
            self.report.failure = Some(failure);
        }
        result
    }

    /// Asks the model and builds the proposal from its choices; a dictation with no free word
    /// asks nothing.
    fn ask_and_choose(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
        budget: DurationMs,
    ) -> Result<Proposal, AiFailure> {
        let Some((question, words)) = question(dictation, &self.description, wish) else {
            return Ok(Proposal::default());
        };
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(budget.0))
            .ok_or(AiFailure::Error)?;
        let text = self.model.ask(&question, deadline)?;
        let layout = dictation.settings().layout();
        let choices = choices(&text, &self.description, layout, question.words())?;
        let made = chosen(dictation.board(), &words, &choices);
        self.report.values = u32::try_from(choices.len()).unwrap_or(u32::MAX);
        self.report.dropped = made.dropped;
        self.dropped_total = self.dropped_total.saturating_add(u64::from(made.dropped));
        Ok(made.proposal)
    }
}

impl<M: Model> Place for AiPlacer<M> {
    /// The placement, asking the model for no longer than the placer's budget or `left`,
    /// whichever is shorter.
    fn propose(
        &mut self,
        dictation: &Dictation,
        wish: &PlaceWish,
        left: DurationMs,
    ) -> Result<Proposal, WishFailed> {
        let budget = DurationMs(self.budget.0.min(left.0));
        self.place_within(dictation, wish, budget)
            .map_err(AiFailure::wish_failed)
    }
}
