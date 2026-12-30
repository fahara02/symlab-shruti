//! Commands: everything that can happen to a dictation. Each comes with the moment it happened.

use std::fmt;

use crate::base::units::{ItemId, PartNo, QuestionId, SampleOffset, Samples, WishId};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::answer::WishAnswer;
use crate::model::layout::{FieldDraft, FieldId};
use crate::model::question::Reply;

/// Sound of one part. Every frame names its part, the part's first sample on the dictation's
/// clock, and its own offset in the part, so lost, doubled and swapped frames are seen.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    /// The part, numbered by the client from 0.
    pub part: PartNo,
    /// The part's first sample on the dictation's clock.
    pub part_start: SampleOffset,
    /// The offset of this frame's first sample in the part.
    pub offset: Samples,
    /// Mono 16-bit samples.
    pub pcm: Vec<i16>,
}

impl fmt::Debug for Frame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Frame")
            .field("part", &self.part)
            .field("part_start", &self.part_start)
            .field("offset", &self.offset)
            .field("samples", &self.pcm.len())
            .finish()
    }
}

/// Where the person's cursor is. Words that fit nowhere may go there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    /// The field; `None`: no cursor.
    pub field: Option<FieldId>,
    /// The row in a group's field, from 1; 0 otherwise.
    pub row: u32,
    /// Everything goes here until the focus changes.
    pub only: bool,
}

/// One command to a dictation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Sound of a part.
    Sound(Frame),
    /// The part is complete with this many samples: write its final text.
    Cut {
        /// The part.
        part: PartNo,
        /// The part's first sample on the dictation's clock.
        part_start: SampleOffset,
        /// Its length.
        length: Samples,
        /// The host heard a voice in it, by its speech detector. When true (or unknown: say
        /// true), a part a recogniser answers with empty text, or too short for every
        /// recogniser, ends as not understood; when false it ends as silence.
        voiced: bool,
    },
    /// The part was no speech; its sound is dropped.
    Discard {
        /// The part.
        part: PartNo,
    },
    /// Sound is refused until unpause; parts not cut are cut at what arrived.
    Pause,
    /// Sound is taken again.
    Unpause,
    /// Parts not yet seen are heard in this language.
    Language {
        /// The language's code.
        code: String,
    },
    /// The person's cursor moved.
    Focus(Focus),
    /// Takes a phrase out, as if it had not been said; `None`: the last one.
    Undo {
        /// The part of the phrase.
        part: Option<PartNo>,
    },
    /// The person's reply to a question.
    Answer {
        /// The question.
        question: QuestionId,
        /// The reply.
        reply: Reply,
    },
    /// The person changed these items: they are the person's from now on.
    Edited {
        /// The items.
        items: Vec<ItemId>,
    },
    /// The text of a part that ended not heard or missing, come later (heard again by the host,
    /// or typed by the person for it): its words become the part's phrase, and a spoken change
    /// waiting on the part is carried out on them.
    LateText {
        /// The part.
        part: PartNo,
        /// Its text.
        text: crate::base::spoken::Spoken,
    },
    /// The dictation ends once parts `0` up to `next_part` are done.
    Stop {
        /// The number after the last part the client sent.
        next_part: PartNo,
    },
    /// Time passed; deadlines are checked.
    Tick,
    /// The answer to a wish.
    Result {
        /// The wish.
        wish: WishId,
        /// Its answer.
        answer: WishAnswer,
    },
    /// The host asks for a new placement although nothing new was heard, for instance after
    /// the person moved an item. With a placement under way, the new wish follows its answer.
    PlaceAgain,
    /// Adds a field, or a group with its fields, at the end of the layout, for the rest of the
    /// dictation. It is checked like the settings; items keep their places. Fields are only
    /// added: none is removed or renamed.
    AddField {
        /// The field.
        field: FieldDraft,
    },
    /// The hub holds parts `first` to `last` and the sound up to `end` for a speaker that was
    /// replaced before it sent them, for `wait_ms`: until then those parts are neither missing
    /// nor cut at what arrived, and a speaker that comes in goes on after them. The parts that
    /// have not come when the hold ends are missing, as any part that never arrived. Not kept
    /// over a rebuild: a host that must keep it journals it and sends it again after the rebuild
    /// with the time left, as the hub does.
    Reserve {
        /// The first part held.
        first: PartNo,
        /// The last part held.
        last: PartNo,
        /// The sample after the held sound.
        end: SampleOffset,
        /// How long the parts are held.
        wait_ms: u64,
    },
}

impl Encode for Focus {
    fn encode(&self, out: &mut Encoder) {
        out.option(self.field.as_ref());
        out.u64(u64::from(self.row));
        out.bool(self.only);
    }
}

impl Decode for Focus {
    fn decode(input: &mut Decoder<'_>) -> Result<Focus, DecodeError> {
        let field = input.option()?;
        let row = input.narrow()?;
        let only = input.bool()?;
        Ok(Focus { field, row, only })
    }
}
