//! Events: what happened to a dictation, numbered from 1 without holes. The events alone
//! determine the state that has to survive a crash; they hold no sound (DESIGN.md).

use crate::base::units::{Epoch, ItemId, PartNo, QuestionId, Revision, Seq, TimeMs};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::command::Focus;
use crate::model::form::VoiceCommand;
use crate::model::item::Placement;
use crate::model::outcome::PlacementFault;
use crate::model::phrase::{Missing, NotHeard, Phrase};
use crate::model::question::{Question, Reply};
use crate::model::settings::Settings;

/// One numbered event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Its number.
    pub seq: Seq,
    /// The moment of the command that caused it.
    pub at: TimeMs,
    /// What happened.
    pub kind: EventKind,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// The dictation started with these settings.
    Started(Box<Settings>),
    /// The dictation was rebuilt from its events after a crash.
    Rebuilt {
        /// The rebuild's number.
        epoch: Epoch,
    },
    /// A part's final text, in the order spoken.
    Phrase(Box<Phrase>),
    /// A part that could not be heard.
    NotHeard(NotHeard),
    /// A part the client discarded.
    Discarded {
        /// The part.
        part: PartNo,
    },
    /// A part that never arrived.
    Missing(Missing),
    /// Parts from `from` on are heard in another language.
    LanguageSet {
        /// The first part in the new language.
        from: PartNo,
        /// The language's code.
        code: String,
    },
    /// The person's cursor moved.
    FocusSet(Focus),
    /// Sound is refused until unpause.
    Paused,
    /// Sound is taken again.
    Unpaused,
    /// A phrase was taken out. Items of the person's built from it stay, named in `kept`.
    Undone {
        /// The phrase's part.
        part: PartNo,
        /// The person's items that keep its words.
        kept: Vec<ItemId>,
    },
    /// Items became the person's.
    Edited {
        /// The items.
        items: Vec<ItemId>,
    },
    /// What changed on the page.
    Placed(Placement),
    /// A question for the person.
    Asked(Question),
    /// The person's reply.
    Answered {
        /// The question.
        question: QuestionId,
        /// The reply.
        reply: Reply,
    },
    /// Stop was received; parts before `next_part` are still awaited.
    Stopping {
        /// The number after the last part.
        next_part: PartNo,
    },
    /// Placements were refused twice; the core put the words no item held "not placed" itself,
    /// in the placement event before this one, so that no host can overlook them.
    LeftNotPlaced {
        /// Why the last placement was refused.
        why: PlacementFault,
    },
    /// A phrase was a spoken command; what it does follows in the same step.
    Spoken {
        /// The command's own part.
        part: PartNo,
        /// The command.
        command: VoiceCommand,
    },
    /// Nothing more follows.
    Finished {
        /// Phrases written.
        phrases: u32,
        /// The last placement's revision.
        revision: Revision,
    },
}

impl Encode for Event {
    fn encode(&self, out: &mut Encoder) {
        self.seq.encode(out);
        self.at.encode(out);
        self.kind.encode(out);
    }
}

impl Encode for EventKind {
    fn encode(&self, out: &mut Encoder) {
        out.tag(self.tag());
        match self {
            EventKind::Started(settings) => settings.encode(out),
            EventKind::Rebuilt { epoch } => epoch.encode(out),
            EventKind::Phrase(phrase) => phrase.encode(out),
            EventKind::NotHeard(not_heard) => not_heard.encode(out),
            EventKind::Discarded { part } => part.encode(out),
            EventKind::Missing(missing) => missing.encode(out),
            EventKind::LanguageSet { from, code } => {
                from.encode(out);
                out.text(code);
            }
            EventKind::FocusSet(focus) => focus.encode(out),
            EventKind::Paused | EventKind::Unpaused => {}
            EventKind::Undone { part, kept } => {
                part.encode(out);
                out.list(kept);
            }
            EventKind::Edited { items } => out.list(items),
            EventKind::Placed(placement) => placement.encode(out),
            EventKind::Asked(question) => question.encode(out),
            EventKind::Answered { question, reply } => {
                question.encode(out);
                reply.encode(out);
            }
            EventKind::Stopping { next_part } => next_part.encode(out),
            EventKind::LeftNotPlaced { why } => why.encode(out),
            EventKind::Spoken { part, command } => {
                part.encode(out);
                command.encode(out);
            }
            EventKind::Finished { phrases, revision } => {
                out.u64(u64::from(*phrases));
                revision.encode(out);
            }
        }
    }
}

impl EventKind {
    /// The tag of this kind in the encoding. Tags never change meaning.
    #[must_use]
    pub const fn tag(&self) -> u8 {
        match self {
            EventKind::Started(_) => 1,
            EventKind::Rebuilt { .. } => 2,
            EventKind::Phrase(_) => 3,
            EventKind::NotHeard(_) => 4,
            EventKind::Discarded { .. } => 5,
            EventKind::Missing(_) => 6,
            EventKind::LanguageSet { .. } => 7,
            EventKind::FocusSet(_) => 8,
            EventKind::Paused => 9,
            EventKind::Unpaused => 10,
            EventKind::Undone { .. } => 11,
            EventKind::Edited { .. } => 12,
            EventKind::Placed(_) => 13,
            EventKind::Asked(_) => 14,
            EventKind::Answered { .. } => 15,
            EventKind::Stopping { .. } => 16,
            EventKind::Finished { .. } => 17,
            EventKind::LeftNotPlaced { .. } => 18,
            EventKind::Spoken { .. } => 19,
        }
    }
}
