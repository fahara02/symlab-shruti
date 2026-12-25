//! Sources of heard words: the phrase of each committed part, and amendments chosen in answer to
//! questions. Each word has a state; words are never changed, only withdrawn or replaced.

use std::collections::BTreeMap;

use crate::base::spoken::Spoken;
use crate::base::units::{AmendmentNo, PartNo};
use crate::model::form::{Form, Rule};
use crate::model::words::{Source, Span, WordRange, words_of};

/// Letters that end a sentence or a clause when a word ends with one: a decisive word before
/// them does not bind the next word. The danda and double danda end sentences in Bangla and
/// Hindi as `.` does in English.
const CLAUSE_ENDS: [char; 7] = ['.', '?', '!', ';', ':', '\u{0964}', '\u{0965}'];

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
    /// Where each word was said, when the recogniser gave word times; empty otherwise.
    pub times: Vec<crate::model::phrase::Stretch>,
    /// The code of the source's language, once known.
    pub language: String,
    /// Which words are decisive in the source's language: a decisive word stays in one item
    /// with the word after it.
    pub decisive: Vec<bool>,
    /// Its words are in doubt: provisional, low confidence or unchecked.
    pub doubtful: bool,
    /// Typed by the person: theirs, never placed by the engine.
    pub persons: bool,
    /// For an amendment: the part whose question it answers. It goes when that phrase is undone.
    pub answers: Option<PartNo>,
    /// For an amendment: the words of that part it stands in for; an empty range marks the
    /// place of words only the second hearing had.
    pub replaces: Option<WordRange>,
    /// For an amendment a spoken change of a decisive word made: the words it replaced, as they
    /// read before. Its words are shown to confirm, with both readings ("right", was "left").
    pub was: Option<Spoken>,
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
        let decisive = vec![false; words.len()];
        SourceText {
            words,
            states,
            decisive,
            times: Vec::new(),
            language: String::new(),
            doubtful,
            persons,
            answers: None,
            replaces: None,
            was: None,
        }
    }

    /// True when the words are shown to confirm: in doubt, or changed by voice from a decisive
    /// word.
    #[must_use]
    pub const fn to_confirm(&self) -> bool {
        self.doubtful || self.was.is_some()
    }

    /// The same words, as the answer to a question about words `range` of a part.
    #[must_use]
    pub fn answering(mut self, part: PartNo, range: WordRange) -> SourceText {
        self.answers = Some(part);
        self.replaces = Some(range);
        self
    }

    /// Marks the words a language counts as decisive.
    pub fn mark_decisive(&mut self, is_decisive: impl Fn(&str) -> bool) {
        let marks = self.words.iter().map(|word| is_decisive(word.as_str()));
        self.decisive = marks.collect();
    }

    /// True when the word is decisive and no sentence or clause ends after it: it must stay with
    /// the word that follows. The danda (`।`, `॥`) ends a sentence like `.`.
    #[must_use]
    pub fn binds_next(&self, word: u32) -> bool {
        let Ok(index) = usize::try_from(word) else {
            return false;
        };
        let decisive = self.decisive.get(index).copied().unwrap_or(false);
        let ends = self
            .words
            .get(index)
            .is_some_and(|w| w.as_str().ends_with(CLAUSE_ENDS));
        decisive && !ends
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

    /// The amendments, in order: the sources after every phrase.
    pub fn amendments(&self) -> impl Iterator<Item = (&Source, &SourceText)> {
        self.texts.range(Source::Amendment(AmendmentNo(0))..)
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

    /// The text of spans with forms: each form's words replaced by what its rule wrote, the rest
    /// as heard, joined by one space; a full stop joins the text before it and a line break
    /// stands without spaces. `None` when a span points past its source.
    #[must_use]
    pub fn text_with_forms(&self, spans: &[Span], forms: &[Form]) -> Option<String> {
        let mut pieces: Vec<(&str, Option<Rule>)> = Vec::new();
        for span in spans {
            let text = self.texts.get(&span.source)?;
            let mut word = span.words.start;
            while word < span.words.end {
                let form = forms
                    .iter()
                    .find(|form| form.span.source == span.source && form.span.words.start == word);
                if let Some(form) = form {
                    pieces.push((form.written.as_str(), Some(form.rule)));
                    word = form.span.words.end.max(word.saturating_add(1));
                    continue;
                }
                let heard = text.words.get(usize::try_from(word).ok()?)?.as_str();
                pieces.push((heard, None));
                word = word.saturating_add(1);
            }
        }
        Some(joined(&pieces))
    }
}

/// Pieces of text joined by one space, except before a full stop and around a line break.
fn joined(pieces: &[(&str, Option<Rule>)]) -> String {
    let mut text = String::new();
    let mut glued = true;
    for (piece, rule) in pieces {
        let breaks = matches!(rule, Some(Rule::NewLine | Rule::NewParagraph));
        if !glued && !breaks && *rule != Some(Rule::FullStop) {
            text.push(' ');
        }
        text.push_str(piece);
        glued = breaks;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::SourceText;
    use crate::base::spoken::Spoken;
    use crate::model::language::normal_form;

    // covers: REQ-SENTENCE-001
    #[test]
    fn a_danda_ends_a_sentence_like_a_full_stop() {
        let marked = |text: &str| {
            let mut source = SourceText::new(&Spoken::new(text.to_owned()), false, false);
            source.mark_decisive(|word| normal_form(word) == "না" || normal_form(word) == "no");
            source
        };
        let danda = marked("ডান জানালা না। বাম জানালা ভাঙা।");
        assert_eq!(danda.len(), 6);
        assert_eq!(danda.decisive, [false, false, true, false, false, false]);
        assert!(!danda.binds_next(2), "না। ends its sentence");
        let double = marked("ডান জানালা না॥ বাম জানালা ভাঙা।");
        assert!(!double.binds_next(2), "না॥ ends its sentence");
        let open = marked("ডান জানালা না বাম জানালা ভাঙা");
        assert!(
            open.binds_next(2),
            "না without a danda keeps the word after it"
        );
        assert!(!marked("left window no. right").binds_next(2));
    }
}
