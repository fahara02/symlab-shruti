//! Spoken changes that were not carried out, and why. A change ("scratch that", "no, <word>",
//! "change <a> to <b>") that cannot be carried out for certain is never a guess: it says why, and
//! its words stay as words, where the person sees them. A change that waits on a part not heard
//! is carried out when that part's text comes later (`Command::LateText`).

use crate::base::spoken::Spoken;
use crate::base::units::{ItemId, PartNo, QuestionId};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::form::VoiceCommand;

/// Why a spoken change was not carried out. A closed list: every reason is one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotCarriedOut {
    /// What the change means may be in a part that was not heard or never arrived, and the
    /// change never reaches past it. It waits: when that part's text comes later, the change is
    /// carried out on it.
    TargetUnknown {
        /// The part not heard, the nearest before the command.
        missing_part: PartNo,
    },
    /// Nothing the change could mean: no phrase before, no decisive word in it, no such words.
    NoTarget,
    /// More than one word the change could mean.
    SeveralTargets,
    /// The words the change means already read what it says.
    AlreadyThatValue,
    /// A decisive word may be hidden in a longer word the language lists, such as "rightward":
    /// the change could mean a part of it.
    HiddenInLongerWord {
        /// The longer word, as heard.
        word: Spoken,
    },
    /// The words the change means belong to the person: an item they edited, or text they
    /// typed in answer to a question (`item` is then `None`).
    BelongsToPerson {
        /// The person's item holding the words.
        item: Option<ItemId>,
    },
    /// A question waits on the words the change means; its answer decides them.
    WaitsOnQuestion {
        /// The question.
        question: QuestionId,
    },
}

impl NotCarriedOut {
    /// The part the change waits for, when it waits for one.
    #[must_use]
    pub const fn waits_for(&self) -> Option<PartNo> {
        match self {
            NotCarriedOut::TargetUnknown { missing_part } => Some(*missing_part),
            NotCarriedOut::NoTarget
            | NotCarriedOut::SeveralTargets
            | NotCarriedOut::AlreadyThatValue
            | NotCarriedOut::HiddenInLongerWord { .. }
            | NotCarriedOut::BelongsToPerson { .. }
            | NotCarriedOut::WaitsOnQuestion { .. } => None,
        }
    }
}

/// A spoken change not carried out: its own phrase stays as words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnmadeChange {
    /// The part of the command's phrase.
    pub part: PartNo,
    /// The command said.
    pub command: VoiceCommand,
    /// Why it was not carried out.
    pub reason: NotCarriedOut,
}

impl Encode for NotCarriedOut {
    fn encode(&self, out: &mut Encoder) {
        match self {
            NotCarriedOut::TargetUnknown { missing_part } => {
                out.tag(1);
                missing_part.encode(out);
            }
            NotCarriedOut::NoTarget => out.tag(2),
            NotCarriedOut::SeveralTargets => out.tag(3),
            NotCarriedOut::AlreadyThatValue => out.tag(4),
            NotCarriedOut::HiddenInLongerWord { word } => {
                out.tag(5);
                word.encode(out);
            }
            NotCarriedOut::BelongsToPerson { item } => {
                out.tag(6);
                out.option(item.as_ref());
            }
            NotCarriedOut::WaitsOnQuestion { question } => {
                out.tag(7);
                question.encode(out);
            }
        }
    }
}

impl Decode for NotCarriedOut {
    fn decode(input: &mut Decoder<'_>) -> Result<NotCarriedOut, DecodeError> {
        let at = input.position();
        Ok(match input.tag()? {
            1 => NotCarriedOut::TargetUnknown {
                missing_part: PartNo::decode(input)?,
            },
            2 => NotCarriedOut::NoTarget,
            3 => NotCarriedOut::SeveralTargets,
            4 => NotCarriedOut::AlreadyThatValue,
            5 => NotCarriedOut::HiddenInLongerWord {
                word: Spoken::decode(input)?,
            },
            6 => NotCarriedOut::BelongsToPerson {
                item: input.option()?,
            },
            7 => NotCarriedOut::WaitsOnQuestion {
                question: QuestionId::decode(input)?,
            },
            _ => return Err(DecodeError::BadTag { at }),
        })
    }
}

impl Encode for UnmadeChange {
    fn encode(&self, out: &mut Encoder) {
        self.part.encode(out);
        self.command.encode(out);
        self.reason.encode(out);
    }
}

impl Decode for UnmadeChange {
    fn decode(input: &mut Decoder<'_>) -> Result<UnmadeChange, DecodeError> {
        Ok(UnmadeChange {
            part: PartNo::decode(input)?,
            command: VoiceCommand::decode(input)?,
            reason: NotCarriedOut::decode(input)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-FIX-001
    #[test]
    fn every_reason_reads_back() {
        let reasons = [
            NotCarriedOut::TargetUnknown {
                missing_part: PartNo(1),
            },
            NotCarriedOut::NoTarget,
            NotCarriedOut::SeveralTargets,
            NotCarriedOut::AlreadyThatValue,
            NotCarriedOut::HiddenInLongerWord {
                word: Spoken::new("rightward".to_owned()),
            },
            NotCarriedOut::BelongsToPerson {
                item: Some(ItemId(3)),
            },
            NotCarriedOut::BelongsToPerson { item: None },
            NotCarriedOut::WaitsOnQuestion {
                question: QuestionId(2),
            },
        ];
        for reason in reasons {
            let change = UnmadeChange {
                part: PartNo(2),
                command: VoiceCommand::CorrectLast,
                reason,
            };
            let mut out = Encoder::new();
            let start = out.bytes().len();
            change.encode(&mut out);
            let mut input = Decoder::new(&out.bytes()[start..]);
            assert_eq!(UnmadeChange::decode(&mut input), Ok(change));
        }
        let mut input = Decoder::new(&[9]);
        assert!(NotCarriedOut::decode(&mut input).is_err());
    }
}
