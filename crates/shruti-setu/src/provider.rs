//! What a provider is: one recognition service (a batch HTTP API, a streaming socket, a local
//! sidecar) behind Shruti's own `Recognise`, with a name and the limits Setu routes by.

use shruti_hear::{Recognise, SoundFormat};

/// One recognition service.
///
/// # Contract
///
/// The contract of `shruti_hear::Recognise` holds (an empty clip refused, the budget kept, never
/// a panic, the language forced, no sound or word in a log or error), and:
/// - `name` is fixed for the provider's life and names the service, never a key or address;
/// - `keyterms_max` is the most key terms the service takes; the router never sends more;
/// - `languages`, when `Some`, lists the only language codes the service hears; the router
///   never asks it for another;
/// - `accepts` lists the sound formats the endpoint's documentation says it takes; a clip's
///   compressed sound (a Sankshep part's Ogg file) is sent only in a format listed there, and
///   every other clip as PCM. The router hands every provider the same request, and each one
///   chooses from its own list.
pub trait Provider: Recognise + Send {
    /// The provider's name, as the router's settings and its records name it.
    fn name(&self) -> &str;

    /// The most key terms the service takes (0: none).
    fn keyterms_max(&self) -> usize {
        100
    }

    /// The only languages it hears, when it says; `None`: whatever it is asked.
    fn languages(&self) -> Option<&[String]> {
        None
    }

    /// The sound formats it takes: PCM only, unless it says more.
    fn accepts(&self) -> &[SoundFormat] {
        &[SoundFormat::Pcm16]
    }
}
