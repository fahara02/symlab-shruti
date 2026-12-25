//! Questions: what only the person can decide. The core raises one when two hearings of a part
//! differ in a decisive word (guarantee 10), and when a phrase said alone is close to a field's
//! spoken name but not equal to it; its words wait in the question until it is answered.

use crate::base::spoken::Spoken;
use crate::base::units::{PartNo, QuestionId};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::words::WordRange;

/// Why a question was raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    /// The two hearings wrote different words here.
    HeardDifferently,
    /// Only one of the two hearings has words here.
    HeardOnce,
    /// The whole phrase, said alone, is close to a field's spoken name but not equal to it: a
    /// heading misheard, or words that only sound like one. Option 1 is the name. While it is
    /// open, every item holding words said after it is shown to confirm.
    NearHeading,
}

/// A question about words of a phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Its id.
    pub id: QuestionId,
    /// Why it was raised.
    pub kind: QuestionKind,
    /// The part whose phrase it is about.
    pub part: PartNo,
    /// The phrase's words it holds; empty when only the second hearing has words here, in which
    /// case `start` marks where they would stand.
    pub words: WordRange,
    /// The choices: 0 is the phrase as written, 1 is what the second hearing wrote, or for a
    /// heading misheard the field's spoken name.
    pub options: Vec<Spoken>,
    /// The option two of three hearings agree on, when a third hearing was asked and agreed
    /// with one of the two. A hint for the person only: nothing is settled without their reply.
    pub recommended: Option<u32>,
}

impl Question {
    /// The text to show for the question, the same for every kind: the words as written now,
    /// option 0 (empty when only the second hearing has words here). A page that does not know
    /// a kind still shows any question by this text and its options.
    #[must_use]
    pub fn text(&self) -> &str {
        self.options.first().map_or("", Spoken::as_str)
    }
}

/// The person's reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// One of the options, by its index.
    Choose(u32),
    /// Text typed by the person: it is theirs from now on.
    Typed(Spoken),
    /// Leave the phrase as written.
    Dismiss,
}

impl Encode for QuestionKind {
    fn encode(&self, out: &mut Encoder) {
        out.tag(match self {
            QuestionKind::HeardDifferently => 1,
            QuestionKind::HeardOnce => 2,
            QuestionKind::NearHeading => 3,
        });
    }
}

impl Decode for QuestionKind {
    fn decode(input: &mut Decoder<'_>) -> Result<QuestionKind, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => Ok(QuestionKind::HeardDifferently),
            2 => Ok(QuestionKind::HeardOnce),
            3 => Ok(QuestionKind::NearHeading),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}

impl Encode for Question {
    fn encode(&self, out: &mut Encoder) {
        self.id.encode(out);
        self.kind.encode(out);
        self.part.encode(out);
        self.words.encode(out);
        out.list(&self.options);
        out.option(self.recommended.as_ref());
    }
}

impl Decode for Question {
    fn decode(input: &mut Decoder<'_>) -> Result<Question, DecodeError> {
        Ok(Question {
            id: QuestionId::decode(input)?,
            kind: QuestionKind::decode(input)?,
            part: PartNo::decode(input)?,
            words: WordRange::decode(input)?,
            options: input.list()?,
            recommended: input.option()?,
        })
    }
}

impl Encode for Reply {
    fn encode(&self, out: &mut Encoder) {
        match self {
            Reply::Choose(index) => {
                out.tag(1);
                out.u64(u64::from(*index));
            }
            Reply::Typed(text) => {
                out.tag(2);
                text.encode(out);
            }
            Reply::Dismiss => out.tag(3),
        }
    }
}

impl Decode for Reply {
    fn decode(input: &mut Decoder<'_>) -> Result<Reply, DecodeError> {
        let at = input.position();
        match input.tag()? {
            1 => input.narrow().map(Reply::Choose),
            2 => Spoken::decode(input).map(Reply::Typed),
            3 => Ok(Reply::Dismiss),
            _ => Err(DecodeError::BadTag { at }),
        }
    }
}
