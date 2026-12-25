//! A command at the end of a phrase: "Left window cracked. Scratch that." heard as one phrase.
//! It acts only when the language switches it on for that command (`trailing_commands`), and
//! only where it is a sentence of its own or stands after a pause in the word times; anywhere
//! else its words stay words. Its own words are withdrawn; "scratch that" also withdraws the
//! sentence before it (the whole phrase, when it has no other sentence, is undone).
//!
//! A text command at the end ("…, new line.") is no action here: its words stay, and the item
//! holding them writes its mark (`placement/forms.rs`).
//!
//! The words a command takes are worked out again from the phrase's words when the `Spoken`
//! event is applied, so the events alone rebuild them.

use crate::base::spoken::Spoken;
use crate::base::units::{DurationMs, ItemId, PartNo, Samples};
use crate::dictation::durable::Durable;
use crate::dictation::stepper::Stepper;
use crate::model::defaults::COMMAND_PAUSE_MS;
use crate::model::event::EventKind;
use crate::model::form::VoiceCommand;
use crate::model::item::Owner;
use crate::model::language::Language;
use crate::model::phrase::{Phrase, Stretch};
use crate::model::settings::Settings;
use crate::model::words::{Source, Span, WordRange, words_of};
use crate::placement::board::Board;
use crate::placement::sources::WordState;
use crate::recognition::compare::Dispute;

/// Letters that end a sentence.
const SENTENCE_ENDS: [char; 8] = [
    '.', '!', '?', '\u{0964}', '\u{0965}', '\u{3002}', '\u{061F}', '\u{2026}',
];
/// Letters that may close a sentence after its end, such as a closing quote.
const CLOSERS: [char; 5] = ['"', '\'', ')', '\u{201D}', '\u{2019}'];

/// A command at the end of a phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trailing {
    /// The command.
    pub command: VoiceCommand,
    /// Its own words.
    pub own: WordRange,
    /// The words it takes out: its own, and for "scratch that" the sentence before.
    pub taken: WordRange,
}

/// The silence before a command at the end of a phrase, in samples.
#[must_use]
pub fn command_pause(settings: &Settings) -> Samples {
    settings
        .sample_rate()
        .samples_in(DurationMs(COMMAND_PAUSE_MS.default))
}

/// The command that ends these words, when it may act there.
#[must_use]
pub fn trailing(
    language: &Language,
    words: &[&str],
    times: &[Stretch],
    pause: Samples,
) -> Option<Trailing> {
    let (command, start) = language.trailing_command(words)?;
    let at_boundary = |at: usize| boundary(words, times, at, pause);
    if !at_boundary(start) {
        return None;
    }
    let from = match command {
        VoiceCommand::UndoLast if language.undoes_last_sentence() => {
            (1..start).rev().find(|at| at_boundary(*at)).unwrap_or(0)
        }
        VoiceCommand::UndoLast => 0,
        VoiceCommand::CorrectLast
        | VoiceCommand::Change
        | VoiceCommand::NextRow
        | VoiceCommand::GoTo
        | VoiceCommand::NewLine
        | VoiceCommand::NewParagraph
        | VoiceCommand::FullStop
        | VoiceCommand::StopDictation
        | VoiceCommand::NextField
        | VoiceCommand::PreviousField => start,
    };
    let range = |from: usize| -> Option<WordRange> {
        Some(WordRange {
            start: u32::try_from(from).ok()?,
            end: u32::try_from(words.len()).ok()?,
        })
    };
    Some(Trailing {
        command,
        own: range(start)?,
        taken: range(from)?,
    })
}

/// True when a sentence ends, or the speaker paused, between word `at - 1` and word `at`.
fn boundary(words: &[&str], times: &[Stretch], at: usize, pause: Samples) -> bool {
    let Some(before) = at.checked_sub(1) else {
        return true;
    };
    let ends = words.get(before).is_some_and(|word| ends_sentence(word));
    let paused = match (times.get(before), times.get(at)) {
        (Some(one), Some(next)) => next.from.0.saturating_sub(one.to.0) >= pause.0,
        (Some(_) | None, _) => false,
    };
    ends || paused
}

/// True when a word ends a sentence.
fn ends_sentence(word: &str) -> bool {
    let word = word.trim_end_matches(|letter| CLOSERS.contains(&letter));
    word.chars()
        .next_back()
        .is_some_and(|letter| SENTENCE_ENDS.contains(&letter))
}

/// True when a dispute's words meet `range`, or stand at its place.
fn meets(words: WordRange, range: WordRange) -> bool {
    if words.is_empty() {
        return words.start >= range.start && words.start <= range.end;
    }
    words.start < range.end && words.end > range.start
}

/// The disputes still to ask once a command at the end took its words: those before them.
#[must_use]
pub fn disputes_left(found: Option<Trailing>, disputes: Vec<Dispute>) -> Vec<Dispute> {
    let Some(found) = found else {
        return disputes;
    };
    let before = |dispute: &Dispute| !meets(dispute.words, found.taken);
    disputes.into_iter().filter(before).collect()
}

/// The words a spoken command of part `part` takes besides its own phrase: its words at the end
/// of a longer phrase (and the sentence before them), or, for "scratch that" said alone in a
/// language that takes back sentences, the last sentence of the phrase before.
#[must_use]
pub fn words_taken(durable: &Durable, part: PartNo, command: VoiceCommand) -> Option<Span> {
    let settings = durable.settings.as_ref()?;
    let text = durable.board.sources.get(Source::Part(part))?;
    let language = settings.language(&text.language)?;
    let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
    if language.command(&words.join(" ")).is_some() {
        let alone = command == VoiceCommand::UndoLast && language.undoes_last_sentence();
        let before = durable.phrases.iter().rev().find(|phrase| **phrase != part);
        let before = before.copied().filter(|_| alone)?;
        let words = last_sentence(&durable.board, settings, before)?;
        let source = Source::Part(before);
        return Some(Span { source, words });
    }
    let found = trailing(language, &words, &text.times, command_pause(settings))?;
    let words = found.taken;
    (found.command == command).then_some(Span {
        source: Source::Part(part),
        words,
    })
}

/// The last sentence of a phrase, back to a sentence end or a pause in its word times, when the
/// phrase has more than one and every word of it is live and free of the person and of
/// questions; `None` otherwise (then the whole phrase is taken back).
#[must_use]
pub fn last_sentence(board: &Board, settings: &Settings, part: PartNo) -> Option<WordRange> {
    let source = Source::Part(part);
    let text = board.sources.get(source)?;
    let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
    let pause = command_pause(settings);
    let last = words.len().checked_sub(1)?;
    let start = (1..=last)
        .rev()
        .find(|at| boundary(&words, &text.times, *at, pause))?;
    let range = WordRange {
        start: u32::try_from(start).ok()?,
        end: text.len(),
    };
    let (persons, asked) = board.reserved_words();
    let free = (range.start..range.end).all(|word| {
        let key = (source, word);
        text.state(word) == Some(WordState::Live)
            && !persons.contains(&key)
            && !asked.contains(&key)
    });
    free.then_some(range)
}

impl Stepper<'_> {
    /// The last sentence "scratch that" said alone takes back from the phrase before it, when
    /// the language takes back sentences and the phrase has more than one.
    pub(crate) fn sentence_to_take(&self, part: PartNo) -> Option<PartNo> {
        let language = self.durable.board.sources.get(Source::Part(part));
        let language = self.settings.language(&language?.language)?;
        let before = self
            .durable
            .phrases
            .iter()
            .rev()
            .find(|phrase| **phrase != part);
        let before = before
            .copied()
            .filter(|_| language.undoes_last_sentence())?;
        last_sentence(&self.durable.board, &self.settings, before).map(|_| before)
    }

    /// After the last sentence of phrase `before` was taken back: the engine's items holding a
    /// word of it go, and their other words are placed again.
    pub(crate) fn sentence_taken(&mut self, before: PartNo) {
        let source = Source::Part(before);
        let withdrawn = |span: &Span| {
            let text = self.durable.board.sources.get(span.source);
            (span.words.start..span.words.end)
                .any(|word| text.and_then(|text| text.state(word)) != Some(WordState::Live))
        };
        let items = self.durable.board.items.iter();
        let engine = items.filter(|item| item.owner == Owner::Engine);
        let holding = engine.filter(|item| {
            item.spans
                .iter()
                .any(|span| span.source == source && withdrawn(span))
        });
        let ids: Vec<ItemId> = holding.map(|item| item.id).collect();
        self.remove_items(ids);
        self.work.place_needed = true;
    }

    /// The command at the end of a phrase, when it may act: no dispute meets its own words or
    /// runs into the words it takes out from before them.
    pub(crate) fn trailing_action(
        &self,
        phrase: &Phrase,
        disputes: &[Dispute],
    ) -> Option<Trailing> {
        let language = self.settings.language(&phrase.language)?;
        let words = words_of(phrase.text.as_str());
        let pause = command_pause(&self.settings);
        let found = trailing(language, &words, &phrase.times, pause)?;
        if found.command.text_rule().is_some() {
            return None;
        }
        let straddles =
            |words: WordRange| words.start < found.taken.start && words.end > found.taken.start;
        let blocked = disputes
            .iter()
            .any(|dispute| meets(dispute.words, found.own) || straddles(dispute.words));
        (!blocked).then_some(found)
    }

    /// Does a command at the end of a phrase. Its `Spoken` event withdraws the words it takes;
    /// "scratch that" over the whole phrase undoes the phrase.
    pub(crate) fn obey_trailing(&mut self, part: PartNo, found: Trailing) {
        let command = found.command;
        self.emit(EventKind::Spoken { part, command });
        match command {
            VoiceCommand::UndoLast if found.taken.start == 0 => self.undo_phrase(part),
            VoiceCommand::UndoLast
            | VoiceCommand::CorrectLast
            | VoiceCommand::Change
            | VoiceCommand::NextRow
            | VoiceCommand::GoTo
            | VoiceCommand::NewLine
            | VoiceCommand::NewParagraph
            | VoiceCommand::FullStop
            | VoiceCommand::StopDictation
            | VoiceCommand::NextField
            | VoiceCommand::PreviousField => {}
        }
    }
}
