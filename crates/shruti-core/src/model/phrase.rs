//! How a part ends: a phrase, not heard, discarded or missing. Every part gets exactly one.

use crate::base::spoken::Spoken;
use crate::base::units::{PartNo, Permille, RecogniserNo, SampleOffset, Samples};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};

/// Samples `from` up to, not including, `to`, that never arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// The first missing sample.
    pub from: SampleOffset,
    /// The sample after the last missing one.
    pub to: SampleOffset,
}

/// A stretch of sound on the dictation's clock: samples `from` up to, not including, `to`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stretch {
    /// The first sample.
    pub from: SampleOffset,
    /// The sample after the last.
    pub to: SampleOffset,
}

/// What keeps a phrase from being settled (guarantee 10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Doubt {
    /// Written by a fallback recogniser.
    pub provisional: bool,
    /// Confidence below the setting.
    pub low_confidence: bool,
    /// A second hearing was set and none came.
    pub unchecked: bool,
    /// The two hearings differ in a decisive word. Questions say where, while the limit of
    /// questions allows; this mark stays even when it does not.
    pub disputed: bool,
    /// A decisive disagreement could not be asked: the limit of questions was reached.
    pub unasked: bool,
}

impl Doubt {
    /// True when nothing keeps the phrase from being settled.
    #[must_use]
    pub const fn is_settled(self) -> bool {
        !self.provisional && !self.low_confidence && !self.unchecked && !self.disputed
    }

    /// True when the phrase's words stay in doubt whatever the person answers: a fallback wrote
    /// them, their confidence is low, the second hearing never came, or a dispute could not be
    /// asked. A dispute that was asked is settled by its answer instead.
    #[must_use]
    pub const fn lasts(self) -> bool {
        self.provisional || self.low_confidence || self.unchecked || self.unasked
    }
}

/// The final text of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    /// The part.
    pub part: PartNo,
    /// Its first sample on the dictation's clock.
    pub start: SampleOffset,
    /// Its length.
    pub length: Samples,
    /// What was heard; empty when no speech was heard.
    pub text: Spoken,
    /// The language it was heard in.
    pub language: String,
    /// Who heard it.
    pub recogniser: RecogniserNo,
    /// The recogniser's confidence, when it gave one.
    pub confidence: Option<Permille>,
    /// What keeps it from being settled.
    pub doubt: Doubt,
    /// Sound that never arrived, at its exact samples.
    pub gaps: Vec<Gap>,
    /// Where each word was said on the dictation's clock, when the recogniser gave word times;
    /// empty otherwise.
    pub times: Vec<Stretch>,
    /// The client heard no voice in the part (its cut said `voiced: false`), yet a recogniser
    /// wrote words for it: a host may show them as doubtful. In the journal it is the phrase
    /// event's tag (`EventKind::Phrase`), not a field, so phrases of older journals read as
    /// they were.
    pub from_unvoiced: bool,
}

/// Why no phrase could be written for a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeardReason {
    /// No recogniser serves the part's language.
    NoRecogniser,
    /// Every recogniser in the order was asked and failed, timed out or was refused.
    AllFailed,
    /// More sound was missing than a part may lack.
    TooManyGaps,
    /// A voice was heard, but the part was shorter than every recogniser of its language takes:
    /// something was said here that nobody heard. A short word ("no") can decide a meaning.
    TooShort,
    /// A voice was heard, but the recogniser answered with empty text: not understood.
    EmptyAnswer,
    /// Silence: the client heard no voice in the part (its cut said `voiced: false`), and the
    /// recogniser answered with empty text, was not asked (the hub's `hearUnvoiced: "skip"`), or
    /// none takes a part that short. No phrase is written and nothing needs looking at; the
    /// part's range still accounts for its samples.
    Unvoiced,
}

/// A part that was cut and could not be heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotHeard {
    /// The part.
    pub part: PartNo,
    /// Its first sample.
    pub start: SampleOffset,
    /// Its length.
    pub length: Samples,
    /// Why.
    pub reason: NotHeardReason,
    /// Sound that never arrived.
    pub gaps: Vec<Gap>,
}

/// A part that never arrived, with the samples where it would have been.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing {
    /// The first part of the run that never arrived.
    pub part: PartNo,
    /// The last part of the run; the same as `part` when one part is missing.
    pub last: PartNo,
    /// The end of the part before it, or 0.
    pub from: SampleOffset,
    /// The start of the part after it, when one is known.
    pub to: Option<SampleOffset>,
}

impl Encode for Gap {
    fn encode(&self, out: &mut Encoder) {
        self.from.encode(out);
        self.to.encode(out);
    }
}

impl Decode for Gap {
    fn decode(input: &mut Decoder<'_>) -> Result<Gap, DecodeError> {
        let from = SampleOffset::decode(input)?;
        let to = SampleOffset::decode(input)?;
        Ok(Gap { from, to })
    }
}

impl Encode for Stretch {
    fn encode(&self, out: &mut Encoder) {
        self.from.encode(out);
        self.to.encode(out);
    }
}

impl Decode for Stretch {
    fn decode(input: &mut Decoder<'_>) -> Result<Stretch, DecodeError> {
        let from = SampleOffset::decode(input)?;
        let to = SampleOffset::decode(input)?;
        Ok(Stretch { from, to })
    }
}

impl Encode for Doubt {
    fn encode(&self, out: &mut Encoder) {
        out.bool(self.provisional);
        out.bool(self.low_confidence);
        out.bool(self.unchecked);
        out.bool(self.disputed);
        out.bool(self.unasked);
    }
}

impl Decode for Doubt {
    fn decode(input: &mut Decoder<'_>) -> Result<Doubt, DecodeError> {
        Ok(Doubt {
            provisional: input.bool()?,
            low_confidence: input.bool()?,
            unchecked: input.bool()?,
            disputed: input.bool()?,
            unasked: input.bool()?,
        })
    }
}

impl Encode for Phrase {
    fn encode(&self, out: &mut Encoder) {
        self.part.encode(out);
        self.start.encode(out);
        self.length.encode(out);
        self.text.encode(out);
        out.text(&self.language);
        self.recogniser.encode(out);
        out.option(self.confidence.as_ref());
        self.doubt.encode(out);
        out.list(&self.gaps);
        out.list(&self.times);
    }
}

impl Decode for Phrase {
    fn decode(input: &mut Decoder<'_>) -> Result<Phrase, DecodeError> {
        Ok(Phrase {
            part: PartNo::decode(input)?,
            start: SampleOffset::decode(input)?,
            length: Samples::decode(input)?,
            text: Spoken::decode(input)?,
            language: input.text()?,
            recogniser: RecogniserNo::decode(input)?,
            confidence: input.option()?,
            doubt: Doubt::decode(input)?,
            gaps: input.list()?,
            times: input.list()?,
            from_unvoiced: false,
        })
    }
}

impl Encode for NotHeardReason {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            NotHeardReason::NoRecogniser => 1,
            NotHeardReason::AllFailed => 2,
            NotHeardReason::TooManyGaps => 4,
            NotHeardReason::TooShort => 5,
            NotHeardReason::EmptyAnswer => 6,
            NotHeardReason::Unvoiced => 7,
        });
    }
}

impl Decode for NotHeardReason {
    fn decode(input: &mut Decoder<'_>) -> Result<NotHeardReason, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(NotHeardReason::NoRecogniser),
            2 => Ok(NotHeardReason::AllFailed),
            4 => Ok(NotHeardReason::TooManyGaps),
            5 => Ok(NotHeardReason::TooShort),
            6 => Ok(NotHeardReason::EmptyAnswer),
            7 => Ok(NotHeardReason::Unvoiced),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for NotHeard {
    fn encode(&self, out: &mut Encoder) {
        self.part.encode(out);
        self.start.encode(out);
        self.length.encode(out);
        self.reason.encode(out);
        out.list(&self.gaps);
    }
}

impl Decode for NotHeard {
    fn decode(input: &mut Decoder<'_>) -> Result<NotHeard, DecodeError> {
        Ok(NotHeard {
            part: PartNo::decode(input)?,
            start: SampleOffset::decode(input)?,
            length: Samples::decode(input)?,
            reason: NotHeardReason::decode(input)?,
            gaps: input.list()?,
        })
    }
}

impl Encode for Missing {
    fn encode(&self, out: &mut Encoder) {
        self.part.encode(out);
        self.last.encode(out);
        self.from.encode(out);
        out.option(self.to.as_ref());
    }
}

impl Decode for Missing {
    fn decode(input: &mut Decoder<'_>) -> Result<Missing, DecodeError> {
        Ok(Missing {
            part: PartNo::decode(input)?,
            last: PartNo::decode(input)?,
            from: SampleOffset::decode(input)?,
            to: input.option()?,
        })
    }
}
