//! What a provider is: one recognition service (a batch HTTP API, a streaming socket, a local
//! sidecar) that hears one clip and answers with Shruti's own types. Setu routes between
//! providers; each provider knows only its own service.

use shruti_core::{DurationMs, SampleRate};
use shruti_hear::{HearFailure, HeardTimed};

/// One clip to hear. Its `Debug` shows lengths only: no sound and no word reaches a log.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Clip<'a> {
    /// Mono 16-bit samples.
    pub sound: &'a [i16],
    /// Their sample rate.
    pub sample_rate: SampleRate,
    /// The language code the clip is heard in (forced: never another).
    pub language: &'a str,
    /// Key terms for the service, already cut to its own limit by the router.
    pub words: &'a [String],
    /// The time this provider has, from the call.
    pub budget: DurationMs,
    /// The request's key for repeated requests (an idempotency key where the service takes one).
    pub key: u64,
}

impl<'a> Clip<'a> {
    /// A clip with no key terms and key 0.
    #[must_use]
    pub const fn new(
        sound: &'a [i16],
        sample_rate: SampleRate,
        language: &'a str,
        budget: DurationMs,
    ) -> Clip<'a> {
        Clip {
            sound,
            sample_rate,
            language,
            words: &[],
            budget,
            key: 0,
        }
    }
}

impl std::fmt::Debug for Clip<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Clip")
            .field("samples", &self.sound.len())
            .field("sample_rate", &self.sample_rate)
            .field("language", &self.language)
            .field("words", &self.words.len())
            .field("budget", &self.budget)
            .finish()
    }
}

/// One recognition service.
///
/// # Contract
///
/// The contract of `shruti_hear::Recognise` holds (an empty clip refused, the budget kept, never
/// a panic, the language forced, no sound or word in a log or error), and:
/// - `name` is fixed for the provider's life and names the service, never a key or address;
/// - `keyterms_max` is the most key terms the service takes; the router never sends more;
/// - `languages`, when `Some`, lists the only language codes the service hears; the router
///   never asks it for another.
pub trait Provider: Send {
    /// The provider's name, as the router's settings and its records name it.
    fn name(&self) -> &str;

    /// Hears one clip.
    ///
    /// # Errors
    ///
    /// Why it was not heard; see `HearFailure`.
    fn hear(&mut self, clip: &Clip<'_>) -> Result<HeardTimed, HearFailure>;

    /// The most key terms the service takes (0: none).
    fn keyterms_max(&self) -> usize {
        100
    }

    /// The only languages it hears, when it says; `None`: whatever it is asked.
    fn languages(&self) -> Option<&[String]> {
        None
    }
}
