//! Events: what happened to a dictation, numbered from 1 without holes. The events alone
//! determine the state that has to survive a crash; they hold no sound (DESIGN.md).

use crate::base::spoken::Spoken;
use crate::base::units::{Epoch, ItemId, PartNo, QuestionId, Revision, Seq, TimeMs};
use crate::encoding::reader::{Decode, DecodeError, Decoder};
use crate::encoding::writer::{Encode, Encoder};
use crate::model::command::Focus;
use crate::model::form::VoiceCommand;
use crate::model::item::Placement;
use crate::model::layout::FieldDraft;
use crate::model::outcome::PlacementFault;
use crate::model::phrase::{Missing, NotHeard, Phrase};
use crate::model::question::{Question, Reply};
use crate::model::settings::Settings;
use crate::model::unmade::UnmadeChange;
use crate::model::words::Span;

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
    /// A spoken correction: the heard words `with`, said in the command's own phrase, stand in
    /// for the words `target`, which are replaced. The new words keep the place of the old ones,
    /// as an amendment; the command's phrase is taken out in the same step.
    Corrected {
        /// The words replaced: one source, live until now.
        target: Span,
        /// The heard words that replace them, in the command's phrase.
        with: Span,
    },
    /// A spoken change that was not carried out, and why; its phrase stays as words. One that
    /// waits on a part not heard is carried out when that part's text comes later.
    NotCarriedOut(UnmadeChange),
    /// The text of a part that ended not heard or missing, given later: its words join the
    /// board as the part's phrase, and a change waiting on the part is carried out on them.
    LateText {
        /// The part.
        part: PartNo,
        /// Its text.
        text: Spoken,
    },
    /// The host asked for a new placement (`Command::PlaceAgain`).
    PlaceAsked,
    /// A field, or a group with its fields, was added at the end of the layout
    /// (`Command::AddField`); the settings from here on have it.
    FieldAdded(Box<FieldDraft>),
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

impl Decode for Event {
    fn decode(input: &mut Decoder<'_>) -> Result<Event, DecodeError> {
        let seq = Seq::decode(input)?;
        let at = TimeMs::decode(input)?;
        let kind = EventKind::decode(input)?;
        Ok(Event { seq, at, kind })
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
            EventKind::Answered { question, reply } => encode_pair(question, reply, out),
            EventKind::Stopping { next_part } => next_part.encode(out),
            EventKind::LeftNotPlaced { why } => why.encode(out),
            EventKind::Finished { phrases, revision } => {
                out.u64(u64::from(*phrases));
                revision.encode(out);
            }
            EventKind::PlaceAsked => {}
            EventKind::FieldAdded(field) => field.encode(out),
            EventKind::Spoken { .. }
            | EventKind::Corrected { .. }
            | EventKind::NotCarriedOut(_)
            | EventKind::LateText { .. } => self.encode_spoken(out),
        }
    }
}

impl EventKind {
    /// Encodes what the kinds of spoken commands carry; nothing for the other kinds.
    fn encode_spoken(&self, out: &mut Encoder) {
        match self {
            EventKind::Spoken { part, command } => {
                part.encode(out);
                command.encode(out);
            }
            EventKind::Corrected { target, with } => {
                target.encode(out);
                with.encode(out);
            }
            EventKind::NotCarriedOut(change) => change.encode(out),
            EventKind::LateText { part, text } => {
                part.encode(out);
                text.encode(out);
            }
            EventKind::Started(_)
            | EventKind::Rebuilt { .. }
            | EventKind::Phrase(_)
            | EventKind::NotHeard(_)
            | EventKind::Discarded { .. }
            | EventKind::Missing(_)
            | EventKind::LanguageSet { .. }
            | EventKind::FocusSet(_)
            | EventKind::Paused
            | EventKind::Unpaused
            | EventKind::Undone { .. }
            | EventKind::Edited { .. }
            | EventKind::Placed(_)
            | EventKind::Asked(_)
            | EventKind::Answered { .. }
            | EventKind::Stopping { .. }
            | EventKind::LeftNotPlaced { .. }
            | EventKind::Finished { .. }
            | EventKind::PlaceAsked
            | EventKind::FieldAdded(_) => {}
        }
    }
}

/// Two values, one after the other.
fn encode_pair(first: &impl Encode, second: &impl Encode, out: &mut Encoder) {
    first.encode(out);
    second.encode(out);
}

impl Decode for EventKind {
    fn decode(input: &mut Decoder<'_>) -> Result<EventKind, DecodeError> {
        let at = input.position();
        let tag = input.tag()?;
        if tag < PAUSED_TAG {
            earlier_kind(tag, at, input)
        } else {
            later_kind(tag, at, input)
        }
    }
}

/// The tag of `EventKind::Paused`, where the kinds are split in two to be read.
const PAUSED_TAG: u8 = 9;

/// The tag of a phrase of a part the client heard no voice in ([`Phrase::from_unvoiced`]).
const UNVOICED_PHRASE_TAG: u8 = 23;

/// Reads a kind with a tag below `PAUSED_TAG`.
fn earlier_kind(tag: u8, at: u64, input: &mut Decoder<'_>) -> Result<EventKind, DecodeError> {
    Ok(match tag {
        1 => EventKind::Started(Box::new(Settings::decode(input)?)),
        2 => EventKind::Rebuilt {
            epoch: Epoch::decode(input)?,
        },
        3 => EventKind::Phrase(Box::new(Phrase::decode(input)?)),
        4 => EventKind::NotHeard(NotHeard::decode(input)?),
        5 => EventKind::Discarded {
            part: PartNo::decode(input)?,
        },
        6 => EventKind::Missing(Missing::decode(input)?),
        7 => EventKind::LanguageSet {
            from: PartNo::decode(input)?,
            code: input.text()?,
        },
        8 => EventKind::FocusSet(Focus::decode(input)?),
        _ => return Err(DecodeError::BadTag { at }),
    })
}

/// Reads a kind with a tag from `PAUSED_TAG` on.
fn later_kind(tag: u8, at: u64, input: &mut Decoder<'_>) -> Result<EventKind, DecodeError> {
    Ok(match tag {
        9 => EventKind::Paused,
        10 => EventKind::Unpaused,
        11 => EventKind::Undone {
            part: PartNo::decode(input)?,
            kept: input.list()?,
        },
        12 => EventKind::Edited {
            items: input.list()?,
        },
        13 => EventKind::Placed(Placement::decode(input)?),
        14 => EventKind::Asked(Question::decode(input)?),
        15 => EventKind::Answered {
            question: QuestionId::decode(input)?,
            reply: Reply::decode(input)?,
        },
        16 => EventKind::Stopping {
            next_part: PartNo::decode(input)?,
        },
        _ => last_kind(tag, at, input)?,
    })
}

/// Reads a kind with a tag above 16.
fn last_kind(tag: u8, at: u64, input: &mut Decoder<'_>) -> Result<EventKind, DecodeError> {
    Ok(match tag {
        17 => EventKind::Finished {
            phrases: input.narrow()?,
            revision: Revision::decode(input)?,
        },
        18 => EventKind::LeftNotPlaced {
            why: PlacementFault::decode(input)?,
        },
        19 => EventKind::Spoken {
            part: PartNo::decode(input)?,
            command: VoiceCommand::decode(input)?,
        },
        20 => EventKind::Corrected {
            target: Span::decode(input)?,
            with: Span::decode(input)?,
        },
        30 => EventKind::NotCarriedOut(UnmadeChange::decode(input)?),
        31 => EventKind::LateText {
            part: PartNo::decode(input)?,
            text: Spoken::decode(input)?,
        },
        21 => EventKind::PlaceAsked,
        22 => EventKind::FieldAdded(Box::new(FieldDraft::decode(input)?)),
        UNVOICED_PHRASE_TAG => {
            let mut phrase = Phrase::decode(input)?;
            phrase.from_unvoiced = true;
            EventKind::Phrase(Box::new(phrase))
        }
        _ => return Err(DecodeError::BadTag { at }),
    })
}

/// Reads a journal: the bytes of `Dictation::encoded`, the encoding's version and then a list
/// of events. Strict: bytes that are not exactly such an encoding are an error, never a
/// different journal, and settings in it are checked again.
///
/// ```
/// use shruti_core::*;
/// let mut draft = SettingsDraft::default();
/// draft.language = "en".to_owned();
/// draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
/// draft.recognisers.push(RecogniserDraft::new("local"));
/// let settings = Settings::check(&draft).expect("valid settings");
/// let (dictation, _) = Dictation::start(settings, TimeMs(0));
/// let events = decode_events(dictation.encoded().bytes()).expect("a journal");
/// assert_eq!(events.as_slice(), dictation.events());
/// assert_eq!(decode_events(&[]), Err(DecodeError::Truncated));
/// ```
///
/// # Errors
/// A `DecodeError` for bytes that are short, damaged, non-canonical or of another version,
/// for bytes after the last event, and for settings that fail the check.
pub fn decode_events(bytes: &[u8]) -> Result<Vec<Event>, DecodeError> {
    let mut input = Decoder::new(bytes);
    input.version()?;
    let events = input.list()?;
    input.finish()?;
    Ok(events)
}

impl EventKind {
    /// The tag of this kind in the encoding. Tags never change meaning. A phrase of a part the
    /// client heard no voice in ([`Phrase::from_unvoiced`]) has a tag of its own, 23, with the
    /// same body: a reader older than it refuses the journal by its tag rather than read the
    /// phrase without the mark.
    #[must_use]
    pub fn tag(&self) -> u8 {
        match self {
            EventKind::Started(_) => 1,
            EventKind::Rebuilt { .. } => 2,
            EventKind::Phrase(phrase) if phrase.from_unvoiced => UNVOICED_PHRASE_TAG,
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
            EventKind::Corrected { .. } => 20,
            EventKind::NotCarriedOut(_) => 30,
            EventKind::LateText { .. } => 31,
            EventKind::PlaceAsked => 21,
            EventKind::FieldAdded(_) => 22,
        }
    }
}
