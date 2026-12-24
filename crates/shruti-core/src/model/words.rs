//! Words of heard text and the spans that point at them. A word is a run of characters between
//! white space; spans count words, so a span always starts and ends on a word's edge.

use crate::base::units::{AmendmentNo, PartNo};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};

/// Where heard words come from: a committed part, or an amendment that replaced some of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// The phrase of a part.
    Part(PartNo),
    /// Text chosen in answer to a question.
    Amendment(AmendmentNo),
}

/// Words `start` up to, not including, `end`, counted from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WordRange {
    /// The first word.
    pub start: u32,
    /// The word after the last.
    pub end: u32,
}

impl WordRange {
    /// The number of words.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// True when the range holds no word.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.end <= self.start
    }

    /// True when `word` lies in the range.
    #[must_use]
    pub const fn holds(self, word: u32) -> bool {
        word >= self.start && word < self.end
    }
}

/// Words of one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    /// Where the words come from.
    pub source: Source,
    /// Which words.
    pub words: WordRange,
}

/// The words of a text, in order.
#[must_use]
pub fn words_of(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

/// The number of words of a text.
#[must_use]
pub fn word_count(text: &str) -> u32 {
    u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX)
}

impl Encode for Source {
    fn encode(&self, out: &mut Encoder) {
        match self {
            Source::Part(part) => {
                out.tag(1);
                part.encode(out);
            }
            Source::Amendment(number) => {
                out.tag(2);
                number.encode(out);
            }
        }
    }
}

impl Decode for Source {
    fn decode(input: &mut Decoder<'_>) -> Result<Source, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => PartNo::decode(input).map(Source::Part),
            2 => AmendmentNo::decode(input).map(Source::Amendment),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for WordRange {
    fn encode(&self, out: &mut Encoder) {
        out.u64(u64::from(self.start));
        out.u64(u64::from(self.end));
    }
}

impl Decode for WordRange {
    fn decode(input: &mut Decoder<'_>) -> Result<WordRange, DecodeError> {
        let start = input.narrow()?;
        let end = input.narrow()?;
        Ok(WordRange { start, end })
    }
}

impl Encode for Span {
    fn encode(&self, out: &mut Encoder) {
        self.source.encode(out);
        self.words.encode(out);
    }
}

impl Decode for Span {
    fn decode(input: &mut Decoder<'_>) -> Result<Span, DecodeError> {
        let source = Source::decode(input)?;
        let words = WordRange::decode(input)?;
        Ok(Span { source, words })
    }
}
