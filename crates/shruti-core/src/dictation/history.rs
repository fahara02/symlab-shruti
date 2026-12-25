//! The audit trail: the event record read as a history a person can follow. What was heard,
//! where words went, what the person changed, which questions were asked and how they were
//! answered, each with its event number and moment. It is the host's record, so entries hold
//! the words; their `Debug` shows lengths only, like every heard text.

use std::collections::BTreeMap;

use crate::base::spoken::Spoken;
use crate::base::units::{Epoch, ItemId, PartNo, QuestionId, RecogniserNo, Revision, Seq, TimeMs};
use crate::model::command::Focus;
use crate::model::event::{Event, EventKind};
use crate::model::form::VoiceCommand;
use crate::model::item::{Certainty, Change, Place};
use crate::model::layout::FieldId;
use crate::model::outcome::PlacementFault;
use crate::model::phrase::{Doubt, NotHeardReason};
use crate::model::question::{Question, QuestionKind, Reply};
use crate::model::unmade::NotCarriedOut;
use crate::model::words::{Source, Span, words_of};

/// One line of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// The number of the event it comes from; a placement gives one entry per item.
    pub seq: Seq,
    /// The moment of that event.
    pub at: TimeMs,
    /// What happened.
    pub what: Happened,
}

/// What happened, in words a host can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// The dictation started, in this language.
    Started {
        /// The starting language's code.
        language: String,
    },
    /// The dictation was rebuilt after a crash.
    Rebuilt {
        /// The rebuild's number.
        epoch: Epoch,
    },
    /// A part was heard.
    Heard {
        /// The part.
        part: PartNo,
        /// The language it was heard in.
        language: String,
        /// Who heard it.
        recogniser: RecogniserNo,
        /// What was heard.
        text: Spoken,
        /// What kept it from being settled.
        doubt: Doubt,
    },
    /// A part could not be heard.
    NotHeard {
        /// The part.
        part: PartNo,
        /// Why.
        reason: NotHeardReason,
    },
    /// The client discarded a part.
    Discarded {
        /// The part.
        part: PartNo,
    },
    /// Parts never arrived.
    Missing {
        /// The first.
        first: PartNo,
        /// The last.
        last: PartNo,
    },
    /// Parts from `from` on are heard in another language.
    LanguageSet {
        /// The first part.
        from: PartNo,
        /// The language's code.
        code: String,
    },
    /// The cursor moved.
    FocusSet(Focus),
    /// Sound was paused (true) or taken again (false).
    Paused(bool),
    /// Words went into an item, new or changed.
    Placed {
        /// The item.
        item: ItemId,
        /// Where it stands.
        place: Place,
        /// Its text.
        text: Spoken,
        /// How sure the placement is.
        certainty: Certainty,
        /// True for a new item, false for one changed.
        new: bool,
    },
    /// An item was taken away.
    Removed {
        /// The item.
        item: ItemId,
    },
    /// The person took a phrase out.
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
    /// A question was asked.
    Asked {
        /// The question.
        question: QuestionId,
        /// Why.
        kind: QuestionKind,
        /// The part it is about.
        part: PartNo,
        /// The choices.
        options: Vec<Spoken>,
        /// The option two of three hearings agree on, when there is one.
        recommended: Option<u32>,
    },
    /// The person answered a question.
    Answered {
        /// The question.
        question: QuestionId,
        /// The reply.
        reply: Reply,
    },
    /// A phrase was a spoken command.
    Spoken {
        /// The command's part.
        part: PartNo,
        /// The command.
        command: VoiceCommand,
    },
    /// A spoken correction replaced heard words by heard words.
    Corrected {
        /// The words replaced.
        target: Span,
        /// Their text.
        replaced: Spoken,
        /// The text that stands in their place.
        with: Spoken,
    },
    /// A spoken change was not carried out; its words stay.
    NotCarriedOut {
        /// The command's part.
        part: PartNo,
        /// The command.
        command: VoiceCommand,
        /// Why.
        reason: NotCarriedOut,
    },
    /// The text of a part not heard came later.
    LateText {
        /// The part.
        part: PartNo,
        /// Its text.
        text: Spoken,
    },
    /// Placements were refused twice; the core showed the words itself.
    LeftNotPlaced {
        /// Why the last placement was refused.
        why: PlacementFault,
    },
    /// Stop was received.
    Stopping {
        /// The number after the last part.
        next_part: PartNo,
    },
    /// The dictation finished.
    Finished {
        /// Phrases written.
        phrases: u32,
        /// The last placement's revision.
        revision: Revision,
    },
    /// The host asked for a new placement.
    PlaceAsked,
    /// A field was added to the layout.
    FieldAdded {
        /// The field's id; a group's fields came with it.
        field: FieldId,
    },
}

/// The words of the record so far, to give spans their text.
#[derive(Default)]
struct Words {
    sources: BTreeMap<Source, Vec<String>>,
    questions: BTreeMap<QuestionId, Question>,
    amendments: u32,
}

/// The event record read as a history. Pure: the same events give the same history.
///
/// ```
/// use shruti_core::*;
/// let mut draft = SettingsDraft::default();
/// draft.language = "en".to_owned();
/// draft.languages.push(LanguageDraft::new("en", &[Script::Latin]));
/// draft.recognisers.push(RecogniserDraft::new("local"));
/// let (dictation, _) = Dictation::start(Settings::check(&draft).expect("valid"), TimeMs(0));
/// let lines = history(dictation.events());
/// assert_eq!(lines[0].what, Happened::Started { language: "en".to_owned() });
/// ```
#[must_use]
pub fn history(events: &[Event]) -> Vec<HistoryEntry> {
    let mut words = Words::default();
    let mut entries = Vec::with_capacity(events.len());
    for event in events {
        let entry = |what: Happened| HistoryEntry {
            seq: event.seq,
            at: event.at,
            what,
        };
        entries.extend(words.describe(&event.kind).into_iter().map(entry));
    }
    entries
}

impl Words {
    /// What one event says, and what it adds to the words known.
    fn describe(&mut self, kind: &EventKind) -> Vec<Happened> {
        match kind {
            EventKind::Phrase(phrase) => {
                self.add(Source::Part(phrase.part), phrase.text.as_str());
                vec![Happened::Heard {
                    part: phrase.part,
                    language: phrase.language.clone(),
                    recogniser: phrase.recogniser,
                    text: phrase.text.clone(),
                    doubt: phrase.doubt,
                }]
            }
            EventKind::Placed(placement) => placement.changes.iter().map(placed).collect(),
            EventKind::Asked(question) => vec![self.asked(question)],
            EventKind::Answered { question, reply } => vec![self.answered(*question, reply)],
            EventKind::Corrected { target, with } => vec![self.corrected(*target, *with)],
            EventKind::LateText { part, text } => vec![self.late_text(*part, text)],
            EventKind::NotCarriedOut(change) => vec![not_carried_out(change)],
            EventKind::PlaceAsked => vec![Happened::PlaceAsked],
            EventKind::FieldAdded(field) => vec![Happened::FieldAdded {
                field: FieldId(field.id.clone()),
            }],
            EventKind::Started(_)
            | EventKind::Rebuilt { .. }
            | EventKind::NotHeard(_)
            | EventKind::Discarded { .. }
            | EventKind::Missing(_)
            | EventKind::LanguageSet { .. }
            | EventKind::FocusSet(_)
            | EventKind::Paused
            | EventKind::Unpaused
            | EventKind::Undone { .. }
            | EventKind::Edited { .. }
            | EventKind::Spoken { .. }
            | EventKind::LeftNotPlaced { .. }
            | EventKind::Stopping { .. }
            | EventKind::Finished { .. } => {
                let plain = sound_and_settings(kind).or_else(|| person_and_end(kind));
                plain.into_iter().collect()
            }
        }
    }

    /// Remembers the words of a source.
    fn add(&mut self, source: Source, text: &str) {
        let words = words_of(text).into_iter().map(str::to_owned).collect();
        let _earlier = self.sources.insert(source, words);
    }

    /// Remembers an amendment, numbered as the board numbers them.
    fn amend(&mut self, text: &str) {
        let source = Source::Amendment(crate::base::units::AmendmentNo(self.amendments));
        self.amendments = self.amendments.saturating_add(1);
        self.add(source, text);
    }

    /// The text of a span, as far as the record holds it.
    fn text_of(&self, span: Span) -> Spoken {
        let words = self
            .sources
            .get(&span.source)
            .map_or(&[][..], Vec::as_slice);
        let start = usize::try_from(span.words.start).unwrap_or(usize::MAX);
        let end = usize::try_from(span.words.end).unwrap_or(usize::MAX);
        Spoken::new(
            words
                .get(start..end)
                .map(|run| run.join(" "))
                .unwrap_or_default(),
        )
    }

    /// A question asked.
    fn asked(&mut self, question: &Question) -> Happened {
        let _earlier = self.questions.insert(question.id, question.clone());
        Happened::Asked {
            question: question.id,
            kind: question.kind,
            part: question.part,
            options: question.options.clone(),
            recommended: question.recommended,
        }
    }

    /// A question answered: a chosen option other than the first, or typed text, is a new
    /// amendment, as on the board.
    fn answered(&mut self, question: QuestionId, reply: &Reply) -> Happened {
        let asked = self.questions.remove(&question);
        let text = match reply {
            Reply::Choose(0) | Reply::Dismiss => None,
            Reply::Choose(index) => asked.and_then(|asked| {
                let index = usize::try_from(*index).ok()?;
                asked
                    .options
                    .get(index)
                    .map(|text| text.as_str().to_owned())
            }),
            Reply::Typed(text) => Some(text.as_str().to_owned()),
        };
        if let Some(text) = text {
            self.amend(&text);
        }
        let reply = reply.clone();
        Happened::Answered { question, reply }
    }

    /// The text of a part not heard, come later: the part's words from now on.
    fn late_text(&mut self, part: PartNo, text: &Spoken) -> Happened {
        self.add(Source::Part(part), text.as_str());
        let text = text.clone();
        Happened::LateText { part, text }
    }

    /// A spoken correction, with the text of both sides.
    fn corrected(&mut self, target: Span, with: Span) -> Happened {
        let replaced = self.text_of(target);
        let with = self.text_of(with);
        self.amend(with.as_str());
        Happened::Corrected {
            target,
            replaced,
            with,
        }
    }
}

/// A spoken change not carried out, with why.
fn not_carried_out(change: &crate::model::unmade::UnmadeChange) -> Happened {
    Happened::NotCarriedOut {
        part: change.part,
        command: change.command,
        reason: change.reason.clone(),
    }
}

/// One change of a placement.
fn placed(change: &Change) -> Happened {
    match change {
        Change::Added(item) | Change::Replaced(item) => Happened::Placed {
            item: item.id,
            place: item.place.clone(),
            text: item.text.clone(),
            certainty: item.certainty,
            new: matches!(change, Change::Added(_)),
        },
        Change::Removed(item) => Happened::Removed { item: *item },
    }
}

/// Events of sound, parts and settings; `None` for the others.
fn sound_and_settings(kind: &EventKind) -> Option<Happened> {
    Some(match kind {
        EventKind::Started(settings) => Happened::Started {
            language: settings.starting_language().to_owned(),
        },
        EventKind::Rebuilt { epoch } => Happened::Rebuilt { epoch: *epoch },
        EventKind::NotHeard(heard) => Happened::NotHeard {
            part: heard.part,
            reason: heard.reason,
        },
        EventKind::Discarded { part } => Happened::Discarded { part: *part },
        EventKind::Missing(missing) => Happened::Missing {
            first: missing.part,
            last: missing.last,
        },
        EventKind::LanguageSet { from, code } => Happened::LanguageSet {
            from: *from,
            code: code.clone(),
        },
        EventKind::FocusSet(focus) => Happened::FocusSet(focus.clone()),
        EventKind::Phrase(_) | EventKind::Placed(_) | EventKind::Asked(_) => return None,
        EventKind::Answered { .. } | EventKind::Corrected { .. } => return None,
        EventKind::Paused | EventKind::Unpaused | EventKind::Undone { .. } => return None,
        EventKind::Edited { .. } | EventKind::Spoken { .. } => return None,
        EventKind::LeftNotPlaced { .. } | EventKind::Stopping { .. } => return None,
        EventKind::Finished { .. } => return None,
        EventKind::NotCarriedOut(_) | EventKind::LateText { .. } => return None,
        EventKind::PlaceAsked | EventKind::FieldAdded(_) => return None,
    })
}

/// Events of the person, of commands and of the end; `None` for the others.
fn person_and_end(kind: &EventKind) -> Option<Happened> {
    Some(match kind {
        EventKind::Paused => Happened::Paused(true),
        EventKind::Unpaused => Happened::Paused(false),
        EventKind::Undone { part, kept } => Happened::Undone {
            part: *part,
            kept: kept.clone(),
        },
        EventKind::Edited { items } => Happened::Edited {
            items: items.clone(),
        },
        EventKind::Spoken { part, command } => Happened::Spoken {
            part: *part,
            command: *command,
        },
        EventKind::LeftNotPlaced { why } => Happened::LeftNotPlaced { why: *why },
        EventKind::Stopping { next_part } => Happened::Stopping {
            next_part: *next_part,
        },
        EventKind::Finished { phrases, revision } => Happened::Finished {
            phrases: *phrases,
            revision: *revision,
        },
        EventKind::Started(_) | EventKind::Rebuilt { .. } | EventKind::Phrase(_) => return None,
        EventKind::NotHeard(_) | EventKind::Discarded { .. } | EventKind::Missing(_) => {
            return None;
        }
        EventKind::LanguageSet { .. } | EventKind::FocusSet(_) | EventKind::Placed(_) => {
            return None;
        }
        EventKind::Asked(_) | EventKind::Answered { .. } | EventKind::Corrected { .. } => {
            return None;
        }
        EventKind::NotCarriedOut(_) | EventKind::LateText { .. } => return None,
        EventKind::PlaceAsked | EventKind::FieldAdded(_) => return None,
    })
}
