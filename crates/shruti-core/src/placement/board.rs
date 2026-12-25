//! The board: every heard word, the items made of them, and the open questions. The dictation
//! changes it only by applying events, so the events alone rebuild it.

use std::collections::{BTreeMap, BTreeSet};

use crate::base::spoken::Spoken;
use crate::base::units::{ItemId, PartNo, QuestionId};
use crate::model::item::{Change, Owner};
use crate::model::question::{Question, Reply};
use crate::model::unmade::UnmadeChange;
use crate::model::words::{Source, Span, WordRange};
use crate::placement::items::Items;
use crate::placement::marks::Marks;
use crate::placement::sources::{SourceText, Sources, WordState};

/// A word: its source and its position there.
pub type WordKey = (Source, u32);

/// A reading a spoken change of a decisive word made: shown to confirm with both readings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedReading {
    /// The amendment that holds the new words.
    pub source: Source,
    /// What it reads now.
    pub now: Spoken,
    /// What it read before the change.
    pub was: Spoken,
}

/// Every heard word, the items made of them, and the open questions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    /// The heard words.
    pub sources: Sources,
    /// The items on the page.
    pub items: Items,
    /// The open questions.
    pub questions: BTreeMap<QuestionId, Question>,
    /// Questions asked so far, answered or not; gives the next id.
    pub questions_asked: u32,
    /// Spoken changes not carried out, by the part of their phrase, whose words stay: the
    /// board tells the person why. One that waits on a part not heard says which.
    pub unmade: BTreeMap<PartNo, UnmadeChange>,
    /// The last event that changed each item and each phrase's reading.
    pub marks: Marks,
}

impl Board {
    /// Adds the phrase of a part.
    pub fn add_phrase(&mut self, part: PartNo, text: &Spoken, doubtful: bool) {
        self.sources
            .add(Source::Part(part), SourceText::new(text, doubtful, false));
    }

    /// Withdraws a phrase's words and closes its questions. Its items are removed by the
    /// placement event that comes with the undo.
    pub fn withdraw(&mut self, part: PartNo) {
        for source in self.sources_of(part) {
            if let Some(text) = self.sources.get_mut(source) {
                let all = WordRange {
                    start: 0,
                    end: text.len(),
                };
                text.set_state(all, WordState::Withdrawn);
            }
        }
        self.questions.retain(|_, question| question.part != part);
        let _taken = self.unmade.remove(&part);
    }

    /// The sources a phrase's undo takes out: the phrase, and the words chosen in answer to its
    /// questions. Text the person typed in answer stays theirs.
    #[must_use]
    pub fn sources_of(&self, part: PartNo) -> Vec<Source> {
        let answers = self
            .sources
            .iter()
            .filter(|(_, text)| text.answers == Some(part) && !text.persons);
        let mut sources: Vec<Source> = answers.map(|(source, _)| *source).collect();
        sources.push(Source::Part(part));
        sources
    }

    /// Items with words of this part, split by owner: the engine's, then the person's.
    #[must_use]
    pub fn items_touching(&self, part: PartNo) -> (Vec<ItemId>, Vec<ItemId>) {
        let sources = self.sources_of(part);
        let touches = |spans: &[crate::model::words::Span]| {
            spans.iter().any(|span| sources.contains(&span.source))
        };
        let touching = self.items.iter().filter(|item| touches(&item.spans));
        let (engine, person): (Vec<_>, Vec<_>) =
            touching.partition(|item| item.owner == Owner::Engine);
        (
            engine.iter().map(|item| item.id).collect(),
            person.iter().map(|item| item.id).collect(),
        )
    }

    /// Records a question.
    pub fn ask(&mut self, question: &Question) {
        self.questions_asked = self.questions_asked.max(question.id.0.saturating_add(1));
        let _previous = self.questions.insert(question.id, question.clone());
    }

    /// Applies the person's reply: the first option or a dismissal keeps the words; the second
    /// option or typed text replaces them with an amendment.
    /// Returns the amendment the reply made, if it made one.
    pub fn answer(&mut self, id: QuestionId, reply: &Reply) -> Option<Source> {
        let question = self.questions.remove(&id)?;
        let replacement = match reply {
            Reply::Choose(0) | Reply::Dismiss => return None,
            Reply::Choose(index) => {
                let chosen = question
                    .options
                    .get(usize::try_from(*index).unwrap_or(usize::MAX));
                chosen.map(|text| {
                    SourceText::new(text, false, false).answering(question.part, question.words)
                })
            }
            Reply::Typed(text) => {
                Some(SourceText::new(text, false, true).answering(question.part, question.words))
            }
        };
        let replacement = replacement?;
        if let Some(text) = self.sources.get_mut(Source::Part(question.part)) {
            text.set_state(question.words, WordState::Replaced);
        }
        Some(self.sources.amend(replacement))
    }

    /// Replaces the words of `target` by the heard words of `with`, as an amendment that keeps
    /// their place: in their phrase, or where the amendment they belong to stands. Returns the
    /// amendment; `None` when either span points at nothing.
    pub fn correct(&mut self, target: Span, with: Span) -> Option<Source> {
        let text = self.sources.text_of(&[with])?;
        let doubtful = self.sources.get(with.source)?.doubtful;
        let (part, at) = match target.source {
            Source::Part(part) => (part, target.words),
            Source::Amendment(_) => {
                let amendment = self.sources.get(target.source)?;
                (amendment.answers?, amendment.replaces?)
            }
        };
        let replacement = SourceText::new(&Spoken::new(text), doubtful, false).answering(part, at);
        self.sources
            .get_mut(target.source)?
            .set_state(target.words, WordState::Replaced);
        Some(self.sources.amend(replacement))
    }

    /// The readings spoken changes of decisive words made, to confirm: each amendment with a
    /// live word, what it reads now and what it read before ("right", was "left").
    #[must_use]
    pub fn changed_readings(&self) -> Vec<ChangedReading> {
        let live = |text: &SourceText| {
            (0..text.len()).any(|word| text.state(word) == Some(WordState::Live))
        };
        let changed = self.sources.iter().filter_map(|(source, text)| {
            let was = text.was.clone().filter(|_| live(text))?;
            let words = WordRange {
                start: 0,
                end: text.len(),
            };
            let now = Spoken::new(self.sources.text_of(&[Span {
                source: *source,
                words,
            }])?);
            Some(ChangedReading {
                source: *source,
                now,
                was,
            })
        });
        changed.collect()
    }

    /// Applies the changes of a placement.
    pub fn apply_changes(&mut self, changes: &[Change]) {
        changes.iter().for_each(|change| self.items.apply(change));
    }

    /// Words no placement may touch: those of the person's items and of open questions.
    #[must_use]
    pub fn reserved_words(&self) -> (BTreeSet<WordKey>, BTreeSet<WordKey>) {
        let mut persons = BTreeSet::new();
        let person_items = self.items.iter().filter(|item| item.owner == Owner::Person);
        for span in person_items.flat_map(|item| item.spans.iter()) {
            persons.extend((span.words.start..span.words.end).map(|word| (span.source, word)));
        }
        let mut asked = BTreeSet::new();
        for question in self.questions.values() {
            let range = question.words.start..question.words.end;
            asked.extend(range.map(|word| (Source::Part(question.part), word)));
        }
        (persons, asked)
    }
}
