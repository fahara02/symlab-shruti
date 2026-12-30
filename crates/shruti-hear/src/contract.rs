//! The contract test suite of [`Recognise`]: any implementation can run it to show that it keeps
//! the contract written on the trait. It needs one clip of speech; every other clip (silence,
//! noise, odd words, an unknown language, a tiny budget) is made here.
//!
//! ```
//! use shruti_core::{DurationMs, SampleRate, TimeMs};
//! use shruti_hear::contract::{ContractInput, check};
//! use shruti_hear::fakes::{Scripted, ScriptedRecogniser};
//! use shruti_hear::FakeClock;
//!
//! let clock = FakeClock::at(TimeMs(0));
//! let mut recogniser = ScriptedRecogniser::new(vec![Scripted::text("hello")]).on(&clock);
//! let input = ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en");
//! assert_eq!(check(&mut recogniser, &clock, &input), Ok(()));
//! ```

use std::panic::{AssertUnwindSafe, catch_unwind};

use shruti_core::{DurationMs, SampleRate};

use crate::clock::Clock;
use crate::recognise::{HearFailure, Heard, HeardTimed, Recognise, Request};

/// Time a recogniser may take beyond its budget to end its work: stopping a worker process and
/// collecting its exit takes some tens of milliseconds on an ordinary computer.
pub const DEADLINE_SLACK_MS: u64 = 500;

/// The budget of the "tiny budget" check: too short for any real hearing.
const TINY_BUDGET_MS: u64 = 1;

/// Length of the long word in the "odd words" check.
const LONG_WORD_CHARS: usize = 10_000;

/// Samples per half period of the noise: a loud square wave.
const NOISE_HALF_PERIOD: usize = 8;

/// What the suite needs from the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractInput {
    /// A clip of speech the recogniser can hear.
    pub speech: Vec<i16>,
    /// Its sample rate.
    pub sample_rate: SampleRate,
    /// Its language's code.
    pub language: String,
    /// A word list sent with it.
    pub words: Vec<String>,
    /// The budget of each call.
    pub budget: DurationMs,
    /// Words the speech holds; when given, at least half of them must be heard.
    pub expected: Option<String>,
}

impl ContractInput {
    /// Speech in a language, with no word list, a 10 s budget and no expected words.
    #[must_use]
    pub fn new(speech: Vec<i16>, sample_rate: SampleRate, language: &str) -> ContractInput {
        ContractInput {
            speech,
            sample_rate,
            language: language.to_owned(),
            words: Vec::new(),
            budget: DurationMs(10_000),
            expected: None,
        }
    }
}

/// One broken clause of the contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractBreak {
    /// The check that found it.
    pub check: &'static str,
    /// What happened, without sound or heard words.
    pub detail: String,
}

/// Runs every check; returns every break found.
///
/// # Errors
///
/// The clauses the recogniser broke.
pub fn check<R: Recognise + ?Sized>(
    recogniser: &mut R,
    clock: &dyn Clock,
    input: &ContractInput,
) -> Result<(), Vec<ContractBreak>> {
    let mut run = Run {
        recogniser,
        clock,
        input,
        breaks: Vec::new(),
    };
    run.empty_clip();
    run.speech("speech is heard");
    run.anything("silence", &vec![0; input.speech.len()], input.budget);
    run.anything("noise", &noise(input.speech.len()), input.budget);
    run.odd_words();
    run.unknown_language();
    run.anything("tiny budget", &input.speech, DurationMs(TINY_BUDGET_MS));
    run.speech("keeps working after the odd calls");
    run.keyed();
    if run.breaks.is_empty() {
        Ok(())
    } else {
        Err(run.breaks)
    }
}

/// One run of the suite.
struct Run<'a, R: Recognise + ?Sized> {
    recogniser: &'a mut R,
    clock: &'a dyn Clock,
    input: &'a ContractInput,
    breaks: Vec<ContractBreak>,
}

impl<R: Recognise + ?Sized> Run<'_, R> {
    /// An empty clip is refused as such.
    fn empty_clip(&mut self) {
        let request = request_for(self.input, &[], self.input.budget);
        let answer = self.attempt("empty clip", &request);
        if let Some(other) = answer.filter(|found| *found != Err(HearFailure::EmptyClip)) {
            self.broke("empty clip", format!("answered {}", shown(&other)));
        }
    }

    /// Speech is heard, and holds the expected words when they are given.
    fn speech(&mut self, check: &'static str) {
        let input = self.input;
        let request = request_for(self.input, &input.speech, input.budget);
        match self.attempt(check, &request) {
            Some(Ok(heard)) => self.expected(check, &heard),
            Some(Err(failure)) => self.broke(check, format!("failed: {failure}")),
            None => {}
        }
    }

    /// Odd word lists (a NUL byte, a very long word) are answered, not a panic.
    fn odd_words(&mut self) {
        let input = self.input;
        let words = vec!["a\0b".to_owned(), "w".repeat(LONG_WORD_CHARS)];
        let request = Request {
            words: &words,
            ..request_for(self.input, &input.speech, input.budget)
        };
        let _answer = self.attempt("odd words", &request);
    }

    /// A language no recogniser serves is answered, not a panic.
    fn unknown_language(&mut self) {
        let input = self.input;
        let request = Request {
            language: "zz-unknown",
            ..request_for(self.input, &input.speech, input.budget)
        };
        let _answer = self.attempt("unknown language", &request);
    }

    /// A keyed hearing (a wish's request key) hears the speech as well, in time, and the word
    /// times it gives, if any, fit the text: one per word, never backwards, inside the clip.
    fn keyed(&mut self) {
        let check = "keyed hearing";
        let input = self.input;
        let request = request_for(input, &input.speech, input.budget);
        let started = self.clock.now();
        let recogniser = &mut *self.recogniser;
        let answer = catch_unwind(AssertUnwindSafe(|| {
            recogniser.hear_keyed(&request, CONTRACT_REQUEST_KEY)
        }));
        let took = self.clock.now().0.saturating_sub(started.0);
        if took > input.budget.0.saturating_add(DEADLINE_SLACK_MS) {
            self.broke(check, format!("took {took} ms of {} ms", input.budget.0));
        }
        match answer {
            Ok(Ok(timed)) => {
                self.expected(check, &timed.heard);
                if let Some(problem) = times_problem(&timed, clip_ms(input)) {
                    self.broke(check, problem);
                }
            }
            Ok(Err(failure)) => self.broke(check, format!("failed: {failure}")),
            Err(_panicked) => self.broke(check, "panicked".to_owned()),
        }
    }

    /// Any answer will do, as long as it is an answer in time.
    fn anything(&mut self, check: &'static str, sound: &[i16], budget: DurationMs) {
        let request = request_for(self.input, sound, budget);
        let _answer = self.attempt(check, &request);
    }

    /// One call, timed; a panic or a late answer is a break. `None` after a panic.
    fn attempt(
        &mut self,
        check: &'static str,
        request: &Request<'_>,
    ) -> Option<Result<Heard, HearFailure>> {
        let started = self.clock.now();
        let recogniser = &mut *self.recogniser;
        let answer = catch_unwind(AssertUnwindSafe(|| recogniser.hear(request)));
        let took = self.clock.now().0.saturating_sub(started.0);
        let allowed = request.budget.0.saturating_add(DEADLINE_SLACK_MS);
        if took > allowed {
            self.broke(check, format!("took {took} ms of {} ms", request.budget.0));
        }
        if answer.is_err() {
            self.broke(check, "panicked".to_owned());
        }
        answer.ok()
    }

    /// Checks the expected words, when given.
    fn expected(&mut self, check: &'static str, heard: &Heard) {
        let Some(expected) = &self.input.expected else {
            if heard.text.is_empty() {
                self.broke(check, "heard nothing".to_owned());
            }
            return;
        };
        let wanted = plain_words(expected);
        let found = plain_words(heard.text.as_str());
        let matched = wanted.iter().filter(|word| found.contains(word)).count();
        if matched.saturating_mul(2) < wanted.len() {
            let detail = format!("{matched} of {} expected words heard", wanted.len());
            self.broke(check, detail);
        }
    }

    /// Notes a break.
    fn broke(&mut self, check: &'static str, detail: String) {
        self.breaks.push(ContractBreak { check, detail });
    }
}

/// The request key of the keyed check: any number a wish could carry.
const CONTRACT_REQUEST_KEY: u64 = 0x5348_5255_5449_0001;

/// The length of the input's speech in milliseconds.
fn clip_ms(input: &ContractInput) -> u64 {
    let samples = u64::try_from(input.speech.len()).unwrap_or(u64::MAX);
    samples
        .saturating_mul(1000)
        .checked_div(u64::from(input.sample_rate.0))
        .unwrap_or(0)
}

/// What is wrong with the word times of a keyed answer, if anything.
fn times_problem(timed: &HeardTimed, clip_ms: u64) -> Option<String> {
    if timed.times.is_empty() {
        return None;
    }
    let words = timed.heard.text.as_str().split_whitespace().count();
    if timed.times.len() != words {
        return Some(format!(
            "{} word times for {words} words",
            timed.times.len()
        ));
    }
    let mut last_end = 0_u32;
    for time in &timed.times {
        let inside = u64::from(time.end_ms) <= clip_ms.saturating_add(DEADLINE_SLACK_MS);
        if time.start_ms > time.end_ms || time.start_ms < last_end || !inside {
            return Some("word times run backwards or outside the clip".to_owned());
        }
        last_end = time.end_ms;
    }
    None
}

/// A request with the input's language and words.
fn request_for<'s>(input: &'s ContractInput, sound: &'s [i16], budget: DurationMs) -> Request<'s> {
    Request {
        sound,
        sample_rate: input.sample_rate,
        language: &input.language,
        words: &input.words,
        budget,
        part: None,
        voiced: true,
        compressed: None,
    }
}

/// An answer, shown without its text.
fn shown(answer: &Result<Heard, HearFailure>) -> String {
    match answer {
        Ok(heard) => format!("{heard:?}"),
        Err(failure) => failure.to_string(),
    }
}

/// A loud square wave of this many samples.
fn noise(samples: usize) -> Vec<i16> {
    (0..samples)
        .map(|index| {
            let half_periods = index.checked_div(NOISE_HALF_PERIOD).unwrap_or(0);
            if half_periods & 1 == 0 {
                i16::MAX
            } else {
                i16::MIN
            }
        })
        .collect()
}

/// Lower-case words of letters and digits, for comparing what was heard with what was said.
fn plain_words(text: &str) -> Vec<String> {
    text.split(|letter: char| !letter.is_alphanumeric() && letter != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_ignore_case_and_marks() {
        assert_eq!(plain_words("No, water. Seen!"), vec!["no", "water", "seen"]);
    }

    #[test]
    fn noise_is_loud() {
        let made = noise(20);
        assert_eq!(made[0], i16::MAX);
        assert_eq!(made[8], i16::MIN);
    }
}
