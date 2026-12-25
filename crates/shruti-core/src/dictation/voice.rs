//! Spoken commands: a phrase that is, as a whole, one of its language's command phrases or fits
//! one of its command patterns. "scratch that" takes out the phrase before; "no, <word>" and
//! "change <a> to <b>" replace heard words by heard words, keeping their place; "next row" and
//! "go to <name>" move the cursor. Every effect is an event, and the command's own words are
//! taken out (withdrawn) in the same step, so they are counted and never placed.
//!
//! A command that cannot act (nothing to correct, no such field, no row) is no command: its
//! phrase stays as words, where the person sees it. A correction whose words two hearings heard
//! differently is not obeyed either: its words stay, and the questions are asked.

use crate::base::units::{ItemId, PartNo};
use crate::dictation::stepper::Stepper;
use crate::model::command::Focus;
use crate::model::defaults::CORRECTION_REACH_PHRASES;
use crate::model::event::EventKind;
use crate::model::form::VoiceCommand;
use crate::model::item::Owner;
use crate::model::language::Language;
use crate::model::layout::FieldShape;
use crate::model::pattern::Matched;
use crate::model::phrase::Phrase;
use crate::model::words::{Source, Span, WordRange, words_of};
use crate::placement::board::WordKey;

/// What a spoken command does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceAction {
    /// Take out the phrase before.
    UndoLast,
    /// Replace the words of `target` by the heard words `with`.
    Correct {
        /// The command said.
        command: VoiceCommand,
        /// The words replaced.
        target: Span,
        /// The heard words that replace them.
        with: Span,
    },
    /// Move the cursor.
    Focus {
        /// The command said.
        command: VoiceCommand,
        /// Where the cursor goes.
        focus: Focus,
    },
}

impl VoiceAction {
    /// The command said.
    fn command(&self) -> VoiceCommand {
        match self {
            VoiceAction::UndoLast => VoiceCommand::UndoLast,
            VoiceAction::Correct { command, .. } | VoiceAction::Focus { command, .. } => *command,
        }
    }
}

impl Stepper<'_> {
    /// What the phrase does when it is a spoken command that can act; `None` when it is words.
    pub(crate) fn voice_action(&self, phrase: &Phrase, disputed: bool) -> Option<VoiceAction> {
        let language = self.settings.language(&phrase.language)?;
        let text = phrase.text.as_str();
        if let Some(command) = language.command(text) {
            return match command {
                VoiceCommand::UndoLast => Some(VoiceAction::UndoLast),
                VoiceCommand::NextRow => self.next_row(),
                VoiceCommand::CorrectLast | VoiceCommand::Change | VoiceCommand::GoTo => None,
            };
        }
        let matched = language.pattern(text).filter(|_| !disputed)?;
        match matched.command {
            VoiceCommand::CorrectLast => self.correct_last(phrase, matched.first, language),
            VoiceCommand::Change => self.change(phrase, matched, language),
            VoiceCommand::GoTo => self.go_to(phrase, matched.first),
            VoiceCommand::UndoLast | VoiceCommand::NextRow => None,
        }
    }

    /// Does a spoken command, then takes its own phrase out.
    pub(crate) fn obey(&mut self, part: PartNo, action: VoiceAction) {
        let command = action.command();
        let sentence = (action == VoiceAction::UndoLast)
            .then(|| self.sentence_to_take(part))
            .flatten();
        self.emit(EventKind::Spoken { part, command });
        match action {
            VoiceAction::UndoLast if sentence.is_some() => {
                sentence
                    .into_iter()
                    .for_each(|before| self.sentence_taken(before));
            }
            VoiceAction::UndoLast => {
                let before = self.durable.phrases.iter().rev().find(|p| **p != part);
                if let Some(before) = before.copied() {
                    self.undo_phrase(before);
                }
            }
            VoiceAction::Correct { target, with, .. } => {
                let replaced = self.engine_items_holding(target);
                self.emit(EventKind::Corrected { target, with });
                self.remove_items(replaced);
            }
            VoiceAction::Focus { focus, .. } => {
                if self.durable.focus != focus {
                    self.emit(EventKind::FocusSet(focus));
                }
            }
        }
        self.undo_phrase(part);
    }

    /// "next row": the cursor's next row, when it stands in a field of a group.
    fn next_row(&self) -> Option<VoiceAction> {
        let focus = &self.durable.focus;
        let field = focus.field.as_ref()?;
        let in_rows = self.settings.layout().shape(field) == Some(FieldShape::InRows);
        let row = focus.row.checked_add(1).filter(|_| in_rows)?;
        let focus = Focus {
            row,
            ..focus.clone()
        };
        let command = VoiceCommand::NextRow;
        Some(VoiceAction::Focus { command, focus })
    }

    /// "go to <name>": the field the language calls so. A field of a group keeps the row the
    /// cursor stands in, or takes the first.
    fn go_to(&self, phrase: &Phrase, name: WordRange) -> Option<VoiceAction> {
        let name = words_in(phrase, name).join(" ");
        let layout = self.settings.layout();
        let field = layout.field_named(&phrase.language, &name)?;
        let now = &self.durable.focus;
        let row = match layout.shape(field)? {
            FieldShape::Plain => 0,
            FieldShape::InRows => now.row.max(1),
            FieldShape::Group => return None,
        };
        let focus = Focus {
            field: Some(field.clone()),
            row,
            only: now.only,
        };
        let command = VoiceCommand::GoTo;
        Some(VoiceAction::Focus { command, focus })
    }

    /// "no, <word>": one heard decisive word replaces the last decisive word of the phrase
    /// before, unless the person holds that word or a question waits on it.
    fn correct_last(
        &self,
        phrase: &Phrase,
        with: WordRange,
        language: &Language,
    ) -> Option<VoiceAction> {
        let word = words_in(phrase, with);
        let decisive = matches!(word.as_slice(), [one] if language.is_decisive(one));
        let before = *self.durable.phrases.last().filter(|_| decisive)?;
        let board = &self.durable.board;
        let keys = self.reading_of(before);
        let is_decisive = |(source, index): &WordKey| {
            let text = board.sources.get(*source);
            let marks = text.map(|text| text.decisive.as_slice()).unwrap_or(&[]);
            marks.get(usize::try_from(*index).ok()?).copied()
        };
        let last = keys
            .into_iter()
            .rev()
            .find(|key| is_decisive(key) == Some(true))?;
        let (persons, asked) = board.reserved_words();
        if persons.contains(&last) || asked.contains(&last) {
            return None;
        }
        Some(VoiceAction::Correct {
            command: VoiceCommand::CorrectLast,
            target: one_word(last)?,
            with: Span {
                source: Source::Part(phrase.part),
                words: with,
            },
        })
    }

    /// "change <a> to <b>": the last occurrence of the words `a`, in one source and free, in the
    /// recent phrases, newest first, is replaced by the heard words `b`.
    fn change(
        &self,
        phrase: &Phrase,
        matched: Matched,
        language: &Language,
    ) -> Option<VoiceAction> {
        let wanted: Vec<String> = words_in(phrase, matched.first)
            .iter()
            .map(|word| language.compared_form(word))
            .collect();
        let reach = usize::try_from(CORRECTION_REACH_PHRASES.default).unwrap_or(usize::MAX);
        let mut recent = self.durable.phrases.iter().rev().take(reach);
        let target = recent.find_map(|part| self.last_occurrence(*part, &wanted, language))?;
        Some(VoiceAction::Correct {
            command: VoiceCommand::Change,
            target,
            with: Span {
                source: Source::Part(phrase.part),
                words: matched.second,
            },
        })
    }

    /// The last run of a phrase's words, in its reading order, that reads `wanted`: in one
    /// source, one word after the other, none held by the person or a question.
    fn last_occurrence(
        &self,
        part: PartNo,
        wanted: &[String],
        language: &Language,
    ) -> Option<Span> {
        let board = &self.durable.board;
        let keys = self.reading_of(part);
        let (persons, asked) = board.reserved_words();
        let form = |(source, index): &WordKey| {
            let text = board.sources.get(*source)?;
            let word = text.words.get(usize::try_from(*index).ok()?)?;
            Some(language.compared_form(word.as_str()))
        };
        let length = wanted.len();
        let starts = (0..=keys.len().saturating_sub(length)).rev();
        starts.filter(|_| length > 0).find_map(|start| {
            let run = keys.get(start..start.checked_add(length)?)?;
            let reads = run.iter().map(form).eq(wanted.iter().cloned().map(Some));
            let free = run
                .iter()
                .all(|key| !persons.contains(key) && !asked.contains(key));
            (reads && free).then(|| run_span(run)).flatten()
        })
    }

    /// The live words of one phrase in reading order, answers in their place.
    fn reading_of(&self, part: PartNo) -> Vec<WordKey> {
        let board = &self.durable.board;
        let belongs = |(source, _): &WordKey| match source {
            Source::Part(own) => *own == part,
            Source::Amendment(_) => {
                board.sources.get(*source).and_then(|text| text.answers) == Some(part)
            }
        };
        board.reading().into_iter().filter(belongs).collect()
    }

    /// The engine's items holding any word of `target`.
    fn engine_items_holding(&self, target: Span) -> Vec<ItemId> {
        let overlaps = |span: &Span| {
            span.source == target.source
                && span.words.start < target.words.end
                && span.words.end > target.words.start
        };
        let items = self.durable.board.items.iter();
        let engine = items.filter(|item| item.owner == Owner::Engine);
        let holding = engine.filter(|item| item.spans.iter().any(overlaps));
        holding.map(|item| item.id).collect()
    }
}

/// The words of a phrase in a range.
fn words_in(phrase: &Phrase, range: WordRange) -> Vec<&str> {
    let words = words_of(phrase.text.as_str());
    let start = usize::try_from(range.start).unwrap_or(usize::MAX);
    let end = usize::try_from(range.end).unwrap_or(usize::MAX);
    words
        .get(start..end)
        .map(<[&str]>::to_vec)
        .unwrap_or_default()
}

/// A span of one word.
fn one_word((source, index): WordKey) -> Option<Span> {
    let end = index.checked_add(1)?;
    let words = WordRange { start: index, end };
    Some(Span { source, words })
}

/// The span of a run of words, when they stand in one source one after the other.
fn run_span(run: &[WordKey]) -> Option<Span> {
    let (source, start) = *run.first()?;
    let in_order = run
        .iter()
        .zip(start..)
        .all(|(key, index)| *key == (source, index));
    let end = start.checked_add(u32::try_from(run.len()).ok()?)?;
    in_order.then_some(Span {
        source,
        words: WordRange { start, end },
    })
}
