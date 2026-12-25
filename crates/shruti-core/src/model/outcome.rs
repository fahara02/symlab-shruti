//! What a step answers: whether the command was taken, refused or ignored, and the faults of the
//! world it met on the way. Faults never stop a step (guarantee 3).

use crate::base::fault::InternalFault;
use crate::base::units::{PartNo, RecogniserNo, Samples, WishId};
use crate::model::answer::WishFailed;

/// The answer to the command itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Taken.
    Taken,
    /// The same command was already taken; it counts once.
    AlreadyHad,
    /// Harmless and without effect, such as a late answer.
    Ignored(Ignored),
    /// Not taken; nothing changed, and the same command may be sent again.
    Refused(Refused),
    /// A rule of the core's own did not hold. Nothing of the step was committed.
    Fault(InternalFault),
}

/// Why a command had no effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ignored {
    /// No wish has this id.
    UnknownWish,
    /// The wish was given up on before its answer came.
    LateAnswer,
    /// The answer is of another kind than the wish asked for.
    WrongKind,
    /// A placement was asked for, but the settings switch placement off.
    PlacementOff,
}

/// Why a command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The dictation has finished.
    Finished,
    /// The dictation is stopping and takes no new sound.
    Stopping,
    /// The dictation is paused.
    Paused,
    /// Sound is missing before this frame; send from `expected` in the part.
    Gap {
        /// The first sample of the part that is missing.
        expected: Samples,
    },
    /// The frame lies past the part's cut.
    PastCut,
    /// A limit would be passed; its name is the setting's.
    OverLimit {
        /// The setting.
        limit: &'static str,
    },
    /// The command contradicts what the dictation knows, such as a part with another start.
    Conflict {
        /// The rule it breaks.
        rule: &'static str,
    },
    /// No such part.
    UnknownPart,
    /// No such open question.
    UnknownQuestion,
    /// No such language.
    UnknownLanguage,
    /// No such field, or a row where none may be.
    UnknownField,
    /// No phrase to undo.
    NothingToUndo,
    /// A field to add that the layout check refuses: `Dictation::check_field` lists why.
    BadField,
}

/// Why a recogniser's answer was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerFault {
    /// More code points than allowed.
    TooLong,
    /// More words than the sound can hold.
    TooManyWords,
    /// Too many letters of a script the language does not allow.
    ForeignScript,
    /// Control characters other than white space.
    ControlCharacters,
    /// Word times that are not one per word, run backwards, or lie outside the part.
    BadTimes,
    /// A phrase recognisers are known to invent over silence, and nothing else.
    Phantom,
    /// One run of words following itself more often than a person says it: a decoding loop.
    Repeats,
}

/// Why a placement was refused as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacementFault {
    /// It was prepared before the person's last change.
    Stale,
    /// A field the layout does not have, or a group itself.
    UnknownField,
    /// A row where none may be, or none where one must be.
    BadRow,
    /// An item without words, or a span without words.
    EmptySpan,
    /// A span past the end of its source.
    SpanOutOfRange,
    /// A span of a source that is gone or was never there.
    SourceGone,
    /// A word in two items.
    WordTwice,
    /// A form outside its item's words, overlapping another, or for an item that does not exist.
    FormOutsideItem,
    /// A rule that does not apply to the words it was asked for, such as a number rule for
    /// "left".
    RuleDoesNotApply,
    /// A decisive word (a side, a negation, a number) apart from the word after it: in another
    /// item, or left out.
    SplitsDecisive,
    /// A word of an item that belongs to the person.
    PersonsWords,
    /// An item to keep that does not exist.
    UnknownItem,
    /// An item to keep that belongs to the person.
    PersonsItem,
    /// One item kept twice.
    KeptTwice,
    /// More items or spans than allowed.
    TooMany,
}

/// A fault of the world met during a step. The step went on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A recogniser could not hear a part.
    HearingFailed {
        /// The part.
        part: PartNo,
        /// The recogniser.
        recogniser: RecogniserNo,
        /// Why.
        why: WishFailed,
    },
    /// A recogniser's answer was refused.
    AnswerRefused {
        /// The part.
        part: PartNo,
        /// The recogniser.
        recogniser: RecogniserNo,
        /// Why.
        why: AnswerFault,
    },
    /// A recogniser did not answer in time.
    HearingTimedOut {
        /// The part.
        part: PartNo,
        /// The recogniser.
        recogniser: RecogniserNo,
    },
    /// Live words were refused or failed.
    LiveFailed {
        /// The part.
        part: PartNo,
    },
    /// A placement was refused as a whole.
    PlacementRefused {
        /// Why.
        why: PlacementFault,
    },
    /// A placement failed or did not come in time.
    PlacementFailed {
        /// The wish.
        wish: WishId,
    },
    /// An accepted placement left words of the phrases it knew uncovered; they are not placed.
    WordsNotCovered {
        /// How many.
        count: u32,
    },
}

impl crate::encoding::writer::Encode for PlacementFault {
    fn encode(&self, out: &mut crate::encoding::writer::Encoder) {
        out.tag(match self {
            PlacementFault::Stale => 1,
            PlacementFault::UnknownField => 2,
            PlacementFault::BadRow => 3,
            PlacementFault::EmptySpan => 4,
            PlacementFault::SpanOutOfRange => 5,
            PlacementFault::SourceGone => 6,
            PlacementFault::WordTwice => 7,
            PlacementFault::SplitsDecisive => 8,
            PlacementFault::PersonsWords => 9,
            PlacementFault::UnknownItem => 10,
            PlacementFault::PersonsItem => 11,
            PlacementFault::KeptTwice => 12,
            PlacementFault::TooMany => 13,
            PlacementFault::FormOutsideItem => 14,
            PlacementFault::RuleDoesNotApply => 15,
        });
    }
}

impl crate::encoding::reader::Decode for PlacementFault {
    fn decode(
        input: &mut crate::encoding::reader::Decoder<'_>,
    ) -> Result<PlacementFault, crate::encoding::reader::DecodeError> {
        let at = input.position();
        let tag = input.tag()?;
        let index = usize::from(tag).checked_sub(1);
        index
            .and_then(|index| PLACEMENT_FAULTS.get(index).copied())
            .ok_or(crate::encoding::reader::DecodeError::BadTag { at })
    }
}

/// Every placement fault in the order of its tag, from 1, so that a tag can be read back.
const PLACEMENT_FAULTS: [PlacementFault; 15] = [
    PlacementFault::Stale,
    PlacementFault::UnknownField,
    PlacementFault::BadRow,
    PlacementFault::EmptySpan,
    PlacementFault::SpanOutOfRange,
    PlacementFault::SourceGone,
    PlacementFault::WordTwice,
    PlacementFault::SplitsDecisive,
    PlacementFault::PersonsWords,
    PlacementFault::UnknownItem,
    PlacementFault::PersonsItem,
    PlacementFault::KeptTwice,
    PlacementFault::TooMany,
    PlacementFault::FormOutsideItem,
    PlacementFault::RuleDoesNotApply,
];
