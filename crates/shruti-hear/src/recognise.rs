//! What a recogniser is: one purpose, to hear a clip in a language with a word list and say what
//! it heard, or why it could not. Every implementation keeps the contract written on
//! [`Recognise`]; [`crate::contract::check`] proves it.

use std::fmt;

use shruti_core::{DurationMs, PartNo, Permille, SampleRate, Spoken, WishFailed, WordTime};

use crate::turns::Diarized;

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
    /// The same sound as the client compressed it (a Sankshep part, its Ogg file), when the
    /// hub has it: a recogniser that accepts the format may send it instead of `sound`, which
    /// always holds the decoded samples. `None` for every other clip.
    pub compressed: Option<Compressed<'a>>,
}

/// A sound format a recogniser may accept: the ids of a recogniser's `accepts` list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum SoundFormat {
    /// 16-bit little-endian PCM (`"pcm16"`), what every recogniser takes.
    Pcm16,
    /// Opus packets in an Ogg file (`"ogg-opus"`, `audio/ogg; codecs=opus`).
    OggOpus,
}

impl SoundFormat {
    /// The format's id in a config's `accepts` list.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            SoundFormat::Pcm16 => "pcm16",
            SoundFormat::OggOpus => "ogg-opus",
        }
    }

    /// The format of an id, if it is one.
    #[must_use]
    pub fn from_id(id: &str) -> Option<SoundFormat> {
        match id {
            "pcm16" => Some(SoundFormat::Pcm16),
            "ogg-opus" => Some(SoundFormat::OggOpus),
            _ => None,
        }
    }
}

/// Sound as the client compressed it, in a container a recogniser may take as it is.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Compressed<'a> {
    /// The container and codec.
    pub format: SoundFormat,
    /// The file's bytes.
    pub bytes: &'a [u8],
}

impl<'a> Compressed<'a> {
    /// Opus packets in an Ogg file.
    #[must_use]
    pub const fn ogg_opus(bytes: &'a [u8]) -> Compressed<'a> {
        Compressed {
            format: SoundFormat::OggOpus,
            bytes,
        }
    }

    /// The bytes when the format is one of `accepts`.
    #[must_use]
    pub fn accepted(&self, accepts: &[SoundFormat]) -> Option<&'a [u8]> {
        accepts.contains(&self.format).then_some(self.bytes)
    }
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
            compressed: None,
        }
    }

    /// The same request with the client's compressed sound beside its samples.
    #[must_use]
    pub const fn with_compressed(mut self, compressed: Compressed<'a>) -> Request<'a> {
        self.compressed = Some(compressed);
        self
    }

    /// The compressed sound, when there is some in a format of `accepts`.
    #[must_use]
    pub fn compressed_in(&self, accepts: &[SoundFormat]) -> Option<&'a [u8]> {
        self.compressed
            .and_then(|compressed| compressed.accepted(accepts))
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
            .field(
                "compressed",
                &self.compressed.map(|compressed| compressed.bytes.len()),
            )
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
    /// The provider refused the key: HTTP 401 or 403, or the service's own word for it. A
    /// key that is wrong, expired or not allowed this model; asking again with it will not help.
    Auth {
        /// The HTTP status, when the refusal came as one.
        status: Option<u16>,
    },
    /// The provider's quota, rate or credit is used up: HTTP 429 or 402, or the service's own
    /// word for it.
    Quota {
        /// The HTTP status, when the refusal came as one.
        status: Option<u16>,
        /// Seconds the provider asked to wait (its `Retry-After`), when it said.
        retry_after_s: Option<u32>,
    },
    /// The TLS handshake failed: a certificate the trusted roots do not vouch for (or no
    /// trusted roots at all, as on a container image without its CA certificates).
    Tls,
    /// The provider refused this request with another 4xx status: a bad request or sound it
    /// does not take.
    Rejected {
        /// The HTTP status.
        status: u16,
    },
}

impl HearFailure {
    /// The failure as the core counts it.
    #[must_use]
    pub const fn wish_failed(self) -> WishFailed {
        match self {
            HearFailure::EmptyClip
            | HearFailure::Refused
            | HearFailure::Auth { .. }
            | HearFailure::Quota { .. }
            | HearFailure::Rejected { .. } => WishFailed::Refused,
            HearFailure::Unavailable | HearFailure::BudgetSpent | HearFailure::Tls => {
                WishFailed::Unavailable
            }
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
            HearFailure::Auth { .. } => "auth",
            HearFailure::Quota { .. } => "quota",
            HearFailure::Tls => "tls",
            HearFailure::Rejected { .. } => "rejected",
        }
    }

    /// The HTTP status the provider answered with, for the failures that carry one.
    #[must_use]
    pub const fn status(self) -> Option<u16> {
        match self {
            HearFailure::Auth { status } | HearFailure::Quota { status, .. } => status,
            HearFailure::Rejected { status } => Some(status),
            HearFailure::EmptyClip
            | HearFailure::Refused
            | HearFailure::Unavailable
            | HearFailure::TimedOut
            | HearFailure::Crashed
            | HearFailure::Broken
            | HearFailure::Error
            | HearFailure::BudgetSpent
            | HearFailure::Tls => None,
        }
    }

    /// Seconds the provider asked to wait before it is asked again, when it said.
    #[must_use]
    pub const fn retry_after_s(self) -> Option<u32> {
        match self {
            HearFailure::Quota { retry_after_s, .. } => retry_after_s,
            HearFailure::EmptyClip
            | HearFailure::Refused
            | HearFailure::Unavailable
            | HearFailure::TimedOut
            | HearFailure::Crashed
            | HearFailure::Broken
            | HearFailure::Error
            | HearFailure::BudgetSpent
            | HearFailure::Auth { .. }
            | HearFailure::Tls
            | HearFailure::Rejected { .. } => None,
        }
    }

    /// The failure an HTTP status other than success stands for, with the response's
    /// `Retry-After` header when it has one. One reading for every recogniser that speaks HTTP:
    ///
    /// - 401, 403: [`HearFailure::Auth`];
    /// - 402, 429: [`HearFailure::Quota`], with `Retry-After` in seconds (a number of seconds or
    ///   an HTTP date);
    /// - 408: [`HearFailure::TimedOut`];
    /// - any other 4xx: [`HearFailure::Rejected`];
    /// - 5xx: [`HearFailure::Unavailable`];
    /// - anything else (a redirect, an unknown status): [`HearFailure::Broken`].
    #[must_use]
    pub fn of_http_status(status: u16, retry_after: Option<&str>) -> HearFailure {
        match status {
            401 | 403 => HearFailure::Auth {
                status: Some(status),
            },
            402 | 429 => HearFailure::Quota {
                status: Some(status),
                retry_after_s: retry_after.and_then(crate::retry_after::seconds),
            },
            408 => HearFailure::TimedOut,
            400..=499 => HearFailure::Rejected { status },
            500..=599 => HearFailure::Unavailable,
            _ => HearFailure::Broken,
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

    /// Hears one clip of a dictation's hearing wish as [`Recognise::hear_keyed`] does, with the
    /// speaker turns the recogniser gave ([`Diarized`]): a recogniser that tells speakers apart,
    /// when it was set to, passes them through as it gave them. The core never sees them; the
    /// hub's edge reads them. The default hears with [`Recognise::hear_keyed`] and gives none.
    ///
    /// # Errors
    ///
    /// Why the clip was not heard; see [`HearFailure`].
    fn hear_diarized(
        &mut self,
        request: &Request<'_>,
        request_key: u64,
    ) -> Result<Diarized, HearFailure> {
        self.hear_keyed(request, request_key).map(Diarized::new)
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
            compressed: None,
        };
        let shown = format!("{request:?}");
        assert!(!shown.contains("engine"));
        assert!(shown.contains("samples: 3"));
    }

    // covers: REQ-SANKSHEP-007
    #[test]
    fn compressed_sound_is_offered_only_in_an_accepted_format() {
        let ogg = *b"OggS";
        let request = Request::new(&[1, 2], SampleRate(16_000), "en", DurationMs(10))
            .with_compressed(Compressed::ogg_opus(&ogg));
        assert_eq!(request.compressed_in(&[SoundFormat::Pcm16]), None);
        let both = [SoundFormat::Pcm16, SoundFormat::OggOpus];
        assert_eq!(request.compressed_in(&both), Some(&ogg[..]));
        assert!(format!("{request:?}").contains("compressed: Some(4)"));
        assert_eq!(SoundFormat::from_id("ogg-opus"), Some(SoundFormat::OggOpus));
        assert_eq!(
            SoundFormat::from_id(SoundFormat::Pcm16.id()),
            Some(SoundFormat::Pcm16)
        );
        assert_eq!(SoundFormat::from_id("opus"), None);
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

    // covers: REQ-FAIL-001
    #[test]
    #[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
    fn statuses_name_the_reason_and_carry_the_status() {
        let auth = HearFailure::of_http_status(401, None);
        assert_eq!(auth, HearFailure::Auth { status: Some(401) });
        assert_eq!(auth.wish_failed(), WishFailed::Refused);
        assert_eq!(auth.name(), "auth");
        assert_eq!(HearFailure::of_http_status(403, None).status(), Some(403));
        let quota = HearFailure::of_http_status(429, Some("7"));
        assert_eq!(quota.name(), "quota");
        assert_eq!(quota.retry_after_s(), Some(7));
        assert_eq!(quota.status(), Some(429));
        assert_eq!(
            HearFailure::of_http_status(402, None),
            HearFailure::Quota {
                status: Some(402),
                retry_after_s: None
            }
        );
        let rejected = HearFailure::of_http_status(400, None);
        assert_eq!(rejected, HearFailure::Rejected { status: 400 });
        assert_eq!(rejected.wish_failed(), WishFailed::Refused);
        assert_eq!(
            HearFailure::of_http_status(404, None),
            HearFailure::Rejected { status: 404 }
        );
        assert_eq!(
            HearFailure::of_http_status(408, None),
            HearFailure::TimedOut
        );
        assert_eq!(
            HearFailure::of_http_status(503, Some("9")),
            HearFailure::Unavailable
        );
        assert_eq!(HearFailure::of_http_status(302, None), HearFailure::Broken);
        assert_eq!(HearFailure::Tls.wish_failed(), WishFailed::Unavailable);
        assert_eq!(HearFailure::Tls.name(), "tls");
        assert_eq!(HearFailure::Tls.status(), None);
    }
}
