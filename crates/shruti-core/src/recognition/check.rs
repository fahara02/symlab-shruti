//! Checks of a recogniser's answer before it counts. An answer is outside input: it may be too
//! long, written in another script, or hold more words than the sound can (DESIGN.md).

use crate::base::spoken::Spoken;
use crate::base::units::{SampleRate, Samples};
use crate::model::language::Language;
use crate::model::limits::LimitsDraft;
use crate::model::outcome::AnswerFault;
use crate::model::words::word_count;

/// What an answer is checked against.
#[derive(Clone, Copy, Debug)]
pub struct AnswerContext<'a> {
    /// The part's language.
    pub language: &'a Language,
    /// The limits.
    pub limits: &'a LimitsDraft,
    /// The part's length.
    pub length: Samples,
    /// The sample rate.
    pub rate: SampleRate,
}

/// Milliseconds per second, to turn a rate per second into a count.
const MS_PER_SECOND: u64 = 1000;

/// Checks an answer. `Ok` when it may count.
pub fn check_answer(text: &Spoken, context: AnswerContext<'_>) -> Result<(), AnswerFault> {
    if text.char_count() > context.limits.answer_chars_max {
        return Err(AnswerFault::TooLong);
    }
    let control = |letter: &char| letter.is_control() && !letter.is_whitespace();
    if text.as_str().chars().any(|letter| control(&letter)) {
        return Err(AnswerFault::ControlCharacters);
    }
    if u64::from(word_count(text.as_str())) > words_allowed(context) {
        return Err(AnswerFault::TooManyWords);
    }
    if is_foreign(text.as_str(), context.language) {
        return Err(AnswerFault::ForeignScript);
    }
    Ok(())
}

/// The most words the part's sound can hold.
fn words_allowed(context: AnswerContext<'_>) -> u64 {
    let duration = context.rate.duration_of(context.length);
    let by_rate = context
        .limits
        .words_per_second_max
        .saturating_mul(duration.0);
    let by_rate = by_rate.checked_div(MS_PER_SECOND).unwrap_or(0);
    by_rate
        .saturating_add(context.limits.words_extra_max)
        .min(context.limits.part_words_max)
}

/// True when the share of letters in scripts the language does not allow is above its limit.
fn is_foreign(text: &str, language: &Language) -> bool {
    let mut letters: u64 = 0;
    let mut foreign: u64 = 0;
    for script in text.chars().filter_map(crate::model::script::Script::of) {
        letters = letters.saturating_add(1);
        if !language.allows(script) {
            foreign = foreign.saturating_add(1);
        }
    }
    language.foreign_share().is_exceeded_by(foreign, letters)
}
