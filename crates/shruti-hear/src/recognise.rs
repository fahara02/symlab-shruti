//! What a recogniser is: one purpose, to hear a clip in a language with a word list and say what
//! it heard, or why it could not. Every implementation keeps the contract written on
//! [`Recognise`]; [`crate::contract::check`] proves it.

use std::fmt;

use shruti_core::{DurationMs, PartNo, Permille, SampleRate, Spoken, WishFailed, WordTime};

/// One clip to hear. Its `Debug` shows lengths only, so no sound or word reaches a log.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Request<'a> {
    /// Mono 16-bit samples.
    pub sound: &'a [i16],
    /// Their sample rate.
    pub sample_rate: SampleRate,
    /// The code of the language the clip is in. The recogniser hears this language only and
    /// never guesses another.
    pub language: &'a str,
    /// The language's word list: words the speaker is likely to say. May be empty.
    pub words: &'a [String],
    /// Time the recogniser has, from the moment `hear` is called. After it the recogniser has
    /// answered, with [`HearFailure::TimedOut`] if nothing better.
    pub budget: DurationMs,
    /// The dictation's part the clip is, when a dictation's driver asks (`None` for live words
    /// and for a clip heard on its own). A recogniser may ignore it.
    pub part: Option<PartNo>,
    /// The client heard a voice in the part, or did not say (true unless its cut said
    /// `voiced: false`). An unvoiced request comes with no word list, and a wrapper must not add
    /// one (a list on silence is how a recogniser comes to "hear" its terms there).
    pub voiced: bool,
}

/// Whether a part the client heard no voice in is sent to a recogniser (a profile's
/// `hearUnvoiced`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum HearUnvoiced {
    /// Ask, with no word list (the default): soft speech can fall under the client's voice
    /// rule, and an empty answer still ends the part as silence.
    #[default]
    Ask,
    /// Ask no recogniser: the part is answered with empty text at once and ends as silence.
    /// Nothing is paid for, and a quiet word the client's voice rule missed is lost.
    Skip,
}

impl<'a> Request<'a> {
    /// A request for this sound in this language, with an empty word list; set `words` after
    /// when the language has one.
    #[must_use]
    pub const fn new(
        sound: &'a [i16],
        sample_rate: SampleRate,
        language: &'a str,
        budget: DurationMs,
    ) -> Request<'a> {
        Request {
            sound,
            sample_rate,
            language,
            words: &[],
            budget,
            part: None,
            voiced: true,
        }
    }
}

impl fmt::Debug for Request<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Request")
            .field("samples", &self.sound.len())
            .field("sample_rate", &self.sample_rate)
            .field("language", &self.language)
            .field("words", &self.words.len())
            .field("budget", &self.budget)
            .finish()
    }
}

/// What a recogniser heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// The text, exactly as the recogniser wrote it. It may be empty: nothing was said.
    pub text: Spoken,
    /// Its confidence, when the recogniser gives one.
    pub confidence: Option<Permille>,
}

/// What a recogniser heard, with the time of each word when it can tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardTimed {
    /// The text and confidence.
    pub heard: Heard,
    /// When each word was said, from the start of the clip; empty when the recogniser does not
    /// say. The driver passes them on only when they fit the text: one per word (words parted by
    /// spaces), never running backwards, inside the clip.
    pub times: Vec<WordTime>,
    /// The recogniser says its text is provisional (its own lower-quality answer, for
    /// instance): the core shows its words "to confirm", as a fallback's.
    pub provisional: bool,
}

/// Why a clip was not heard. The names say where it went wrong, never what was said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum HearFailure {
    /// The clip had no sample. Refused at our edge: some runtimes crash on an empty batch.
    EmptyClip,
    /// The recogniser refused the request: a language, sample rate or size it does not take.
    Refused,
    /// The recogniser is not there: not started, its restarts used up, or out of reach.
    Unavailable,
    /// The budget ran out before an answer.
    TimedOut,
    /// The runtime crashed or aborted while hearing.
    Crashed,
    /// The runtime answered something that is not an answer.
    Broken,
    /// Anything else that went wrong.
    Error,
    /// The money set aside for the recognisers that cost money is spent for now: the part is
    /// kept and asked again later.
    BudgetSpent,
}

impl HearFailure {
    /// The failure as the core counts it.
    #[must_use]
    pub const fn wish_failed(self) -> WishFailed {
        match self {
            HearFailure::EmptyClip | HearFailure::Refused => WishFailed::Refused,
            HearFailure::Unavailable | HearFailure::BudgetSpent => WishFailed::Unavailable,
            HearFailure::TimedOut
            | HearFailure::Crashed
            | HearFailure::Broken
            | HearFailure::Error => WishFailed::Error,
        }
    }

    /// A short name, for counting and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            HearFailure::EmptyClip => "empty clip",
            HearFailure::Refused => "refused",
            HearFailure::Unavailable => "unavailable",
            HearFailure::TimedOut => "timed out",
            HearFailure::Crashed => "crashed",
            HearFailure::Broken => "broken answer",
            HearFailure::Error => "error",
            HearFailure::BudgetSpent => "budget spent",
        }
    }
}

impl fmt::Display for HearFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl std::error::Error for HearFailure {}

/// A recogniser: hears one clip at a time.
///
/// # Contract
///
/// 1. An empty clip is refused with [`HearFailure::EmptyClip`], before any runtime sees it.
/// 2. `hear` returns within the request's budget, plus a small slack for ending the work
///    ([`crate::contract::DEADLINE_SLACK_MS`]). A recogniser that cannot stop its runtime in
///    time stops the runtime's process.
/// 3. It never panics, whatever the sound, language or words: every failure is a
///    [`HearFailure`].
/// 4. The language is forced: it hears the named language and never another.
/// 5. After any failure the next call is heard normally, or fails with its own reason.
/// 6. One clip at a time: `&mut self` keeps a second call out while one runs.
/// 7. No sound and no heard or listed word goes into a log or an error text.
///
/// The text is the recogniser's own; nothing between it and the core changes a word.
pub trait Recognise {
    /// Hears one clip.
    ///
    /// # Errors
    ///
    /// Why the clip was not heard; see [`HearFailure`].
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure>;

    /// Hears one clip of a dictation's hearing wish, keeping the same contract.
    ///
    /// `request_key` is the wish's key for repeated requests
    /// ([`shruti_core::HearWish::request_key`]): a recogniser that serves a provider taking such
    /// a key sends it. Word times are given when the recogniser has them. The default hears with
    /// [`Recognise::hear`] and gives no times.
    ///
    /// # Errors
    ///
    /// Why the clip was not heard; see [`HearFailure`].
    fn hear_keyed(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<HeardTimed, HearFailure> {
        let _unused = request_key;
        self.hear(request).map(|heard| HeardTimed {
            heard,
            times: Vec::new(),
            provisional: false,
        })
    }
}

/// Refuses an empty clip: the first line of every `hear`.
///
/// # Errors
///
/// [`HearFailure::EmptyClip`] when the request holds no sample.
pub const fn refuse_empty(request: &Request<'_>) -> Result<(), HearFailure> {
    if request.sound.is_empty() {
        return Err(HearFailure::EmptyClip);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_shows_no_sound_and_no_word() {
        let words = vec!["engine".to_owned()];
        let request = Request {
            sound: &[7, 7, 7],
            sample_rate: SampleRate(16_000),
            language: "en",
            words: &words,
            budget: DurationMs(10),
            part: None,
            voiced: true,
        };
        let shown = format!("{request:?}");
        assert!(!shown.contains("engine"));
        assert!(shown.contains("samples: 3"));
    }

    #[test]
    fn failures_map_to_the_core() {
        assert_eq!(HearFailure::EmptyClip.wish_failed(), WishFailed::Refused);
        assert_eq!(
            HearFailure::Unavailable.wish_failed(),
            WishFailed::Unavailable
        );
        assert_eq!(HearFailure::Crashed.wish_failed(), WishFailed::Error);
    }
}
