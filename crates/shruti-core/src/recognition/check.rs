//! Checks of a recogniser's answer before it counts. An answer is outside input: it may be too
//! long, written in another script, or hold more words than the sound can (DESIGN.md).

use crate::base::spoken::Spoken;
use crate::base::units::{SampleRate, Samples};
use crate::model::language::{Language, normal_form};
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
    check_invented(text.as_str(), context)
}

/// Longest run of words checked for looping; longer loops are rare and cost more to find.
const LOOP_WORDS_MAX: usize = 4;

/// Refuses text a recogniser invented rather than heard: a known phantom phrase alone, or a
/// run of words that follows itself more often than people speak.
fn check_invented(text: &str, context: AnswerContext<'_>) -> Result<(), AnswerFault> {
    if context.language.is_phantom(text) {
        return Err(AnswerFault::Phantom);
    }
    let words: Vec<String> = text.split_whitespace().map(normal_form).collect();
    let limit = usize::try_from(context.limits.repeats_max).unwrap_or(usize::MAX);
    if (1..=LOOP_WORDS_MAX).any(|size| loops(&words, size, limit)) {
        return Err(AnswerFault::Repeats);
    }
    Ok(())
}

/// True when some run of `size` words follows itself more than `limit` times in a row.
fn loops(words: &[String], size: usize, limit: usize) -> bool {
    let mut start: usize = 0;
    while let Some(run) = words.get(start..start.saturating_add(size)) {
        let mut count: usize = 1;
        let mut next = start.saturating_add(size);
        while words.get(next..next.saturating_add(size)) == Some(run) {
            count = count.saturating_add(1);
            next = next.saturating_add(size);
        }
        if count > limit {
            return true;
        }
        start = start.saturating_add(1);
    }
    false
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

/// True when a text has letters and they fit the language: the share of letters in scripts it
/// does not allow stays within its limit.
#[must_use]
pub fn fits_language(text: &str, language: &Language) -> bool {
    let has_letters = text
        .chars()
        .any(|letter| crate::model::script::Script::of(letter).is_some());
    has_letters && !is_foreign(text, language)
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

#[cfg(test)]
mod tests {
    use super::loops;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    // covers: REQ-DOUBT-010
    #[test]
    fn a_decoding_loop_is_found_and_speech_is_not() {
        assert!(loops(&words("the the the the the"), 1, 4));
        assert!(loops(&words("a b a b a b a b a b"), 2, 4));
        assert!(!loops(&words("no no water"), 1, 4));
        assert!(!loops(&words("left side then right side"), 2, 4));
    }
}
