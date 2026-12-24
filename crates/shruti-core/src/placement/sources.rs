//! Sources of heard words: the phrase of each committed part, and amendments chosen in answer to
//! questions. Each word has a state; words are never changed, only withdrawn or replaced.

use std::collections::BTreeMap;

use crate::base::spoken::Spoken;
use crate::base::units::{AmendmentNo, PartNo};
use crate::model::words::{Source, WordRange, words_of};

/// What became of a heard word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordState {
    /// It may be placed.
    Live,
    /// Its phrase was undone by the person.
    Withdrawn,
    /// An answer replaced it.
    Replaced,
}

/// The words of one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceText {
    /// The words, in order. Private: `Debug` shows their lengths only.
    pub words: Vec<Spoken>,
    /// What became of each.
    pub states: Vec<WordState>,
    /// Its words are in doubt: provisional, low confidence or unchecked.
    pub doubtful: bool,
    /// Typed by the person: theirs, never placed by the engine.
    pub persons: bool,
    /// For an amendment: the part whose question it answers. It goes when that phrase is undone.
    pub answers: Option<PartNo>,
}

impl SourceText {
    /// The words of a text, all live.
    #[must_use]
    pub fn new(text: &Spoken, doubtful: bool, persons: bool) -> SourceText {
        let words: Vec<Spoken> = words_of(text.as_str())
            .into_iter()
            .map(|word| Spoken::new(word.to_owned()))
            .collect();
        let states = vec![WordState::Live; words.len()];
        SourceText {
            words,
            states,
            doubtful,
            persons,
            answers: None,
        }
    }

    /// The same words, as the answer to a question about a part.
    #[must_use]
    pub fn answering(mut self, part: PartNo) -> SourceText {
        self.answers = Some(part);
        self
    }

    /// The number of words.
    #[must_use]
    pub fn len(&self) -> u32 {
        u32::try_from(self.words.len()).unwrap_or(u32::MAX)
    }

    /// True when it has no word.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The state of a word, or `None` past the end.
    #[must_use]
    pub fn state(&self, word: u32) -> Option<WordState> {
        self.states.get(usize::try_from(word).ok()?).copied()
    }

    /// Sets the state of every word in `range`.
    pub fn set_state(&mut self, range: WordRange, state: WordState) {
        let start = usize::try_from(range.start).unwrap_or(usize::MAX);
        let end = usize::try_from(range.end)
            .unwrap_or(usize::MAX)
            .min(self.states.len());
        self.states
            .get_mut(start..end)
            .into_iter()
            .for_each(|words| words.fill(state));
    }
}

/// All sources of one dictation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    texts: BTreeMap<Source, SourceText>,
    next_amendment: AmendmentNo,
}

impl Sources {
    /// Adds a source.
    pub fn add(&mut self, source: Source, text: SourceText) {
        let _replaced = self.texts.insert(source, text);
    }

    /// Adds an amendment and returns its source.
    pub fn amend(&mut self, text: SourceText) -> Source {
        let source = Source::Amendment(self.next_amendment);
        self.next_amendment = AmendmentNo(self.next_amendment.0.saturating_add(1));
        self.add(source, text);
        source
    }

    /// A source's words.
    #[must_use]
    pub fn get(&self, source: Source) -> Option<&SourceText> {
        self.texts.get(&source)
    }

    /// A source's words, to change their states.
    pub fn get_mut(&mut self, source: Source) -> Option<&mut SourceText> {
        self.texts.get_mut(&source)
    }

    /// Every source, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&Source, &SourceText)> {
        self.texts.iter()
    }

    /// The text of a span: its words joined by one space; `None` when it points past its source.
    #[must_use]
    pub fn text_of(&self, spans: &[crate::model::words::Span]) -> Option<String> {
        let mut pieces: Vec<&str> = Vec::new();
        for span in spans {
            let text = self.texts.get(&span.source)?;
            let start = usize::try_from(span.words.start).ok()?;
            let end = usize::try_from(span.words.end).ok()?;
            pieces.extend(text.words.get(start..end)?.iter().map(Spoken::as_str));
        }
        Some(pieces.join(" "))
    }
}
