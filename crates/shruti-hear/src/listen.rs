//! A live pass that hears a part's sound as it arrives: a streaming recogniser, apart from the
//! record path.
//!
//! When a [`crate::World`] has a [`Listen`], the [`crate::Driver`] gives it every frame of
//! sound the dictation took (for profiles that show live words), tells it when a part is cut,
//! and answers the core's wishes to read live words from it instead of asking the live
//! recogniser. The core then shows the words as it shows any live words: settled and moving,
//! for the open part only. Nothing of the record path waits on a listener: its calls return at
//! once, and a part's hearing never passes through it.

use std::sync::Arc;

use shruti_core::{Answer, Command, Dictation, Language, Note, PartNo, SampleRate, Spoken, Step};

use crate::recognise::HearFailure;

/// Sound of a part, as the dictation took it. Its `Debug` form shows counts, never sound.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct LiveSound<'a> {
    /// The part.
    pub part: PartNo,
    /// The part's language code.
    pub language: &'a str,
    /// The sample rate.
    pub sample_rate: SampleRate,
    /// The language's own words, to help the service (key terms).
    pub words: &'a [String],
    /// Mono 16-bit samples, following the part's sound before them.
    pub pcm: &'a [i16],
}

impl std::fmt::Debug for LiveSound<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveSound")
            .field("part", &self.part)
            .field("sample_rate", &self.sample_rate)
            .field("words", &self.words.len())
            .field("samples", &self.pcm.len())
            .finish_non_exhaustive()
    }
}

impl<'a> LiveSound<'a> {
    /// Sound of `part` in `language` at `sample_rate`, with no words to help.
    #[must_use]
    pub const fn new(
        part: PartNo,
        language: &'a str,
        sample_rate: SampleRate,
        pcm: &'a [i16],
    ) -> LiveSound<'a> {
        LiveSound {
            part,
            language,
            sample_rate,
            words: &[],
            pcm,
        }
    }
}

/// A live pass fed with sound as it arrives.
///
/// # Contract
///
/// - no call waits on the network or on another dictation: a call returns within a few
///   milliseconds, whatever the service does;
/// - sound of a part other than the one it hears ends the old part's stream and begins one for
///   the new part;
/// - no sound, word, text or key reaches a log, an error or a `Debug` form.
pub trait Listen: Send {
    /// Sound of the open part, taken by the dictation.
    fn sound(&mut self, sound: &LiveSound<'_>);

    /// The part was cut: its stream ends; the record path hears the part.
    fn cut(&mut self, part: PartNo);

    /// Everything heard of `part` so far, as one text.
    ///
    /// # Errors
    ///
    /// `BudgetSpent` while the live pass is stopped or its budget is spent; `Unavailable` when
    /// no stream hears `part`.
    fn read(&mut self, part: PartNo) -> Result<Spoken, HearFailure>;
}

/// Gives the listener what one command and its step mean: the sound the dictation took, and a
/// cut it took. Only for dictations that show live words.
pub(crate) fn follow(
    listen: &mut dyn Listen,
    dictation: &Dictation,
    command: &Command,
    step: &Step,
) {
    let settings = dictation.settings();
    if !settings.live_words() || step.answer != Answer::Taken {
        return;
    }
    if let Command::Sound(frame) = command {
        let language = dictation.durable().language_of(frame.part);
        let words: Arc<[String]> = settings
            .language(language)
            .map(Language::words)
            .unwrap_or_default();
        let sound = LiveSound {
            words: &words,
            ..LiveSound::new(frame.part, language, settings.sample_rate(), &frame.pcm)
        };
        listen.sound(&sound);
    } else if let Command::Cut { part, .. } = command {
        listen.cut(*part);
    }
}

/// Tells the listener of the parts the engine cut in these steps.
pub(crate) fn engine_cuts(listen: &mut dyn Listen, steps: &[Step]) {
    for note in steps.iter().flat_map(|step| &step.notes) {
        if let Note::CutByEngine { part, .. } = note {
            listen.cut(*part);
        }
    }
}
