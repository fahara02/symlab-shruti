//! Spoken changes, judged before they are carried out: "scratch that", "no, <word>" and
//! "change <a> to <b>". A change is carried out only when what it means is certain; otherwise it
//! is not, an event says why (`NotCarriedOut`), and its phrase stays as words.
//!
//! A change never reaches past a part that was not heard or never arrived: what it means may be
//! in that part. It waits, and the board shows it waiting; when the part's text comes later
//! (`Command::LateText`), the change is carried out on that part, in the same step, by events,
//! so that replaying them gives the same result.

use crate::base::spoken::Spoken;
use crate::base::units::PartNo;
use crate::dictation::stepper::Stepper;
use crate::dictation::trailing::words_taken;
use crate::dictation::voice::{VoiceAction, one_word, run_span};
use crate::model::defaults::CORRECTION_REACH_PHRASES;
use crate::model::event::EventKind;
use crate::model::form::VoiceCommand;
use crate::model::language::Language;
use crate::model::outcome::{Answer, Refused};
use crate::model::pattern::Matched;
use crate::model::phrase::Phrase;
use crate::model::unmade::{NotCarriedOut, UnmadeChange};
use crate::model::words::{Source, Span, WordRange, words_of};
use crate::placement::board::WordKey;
use crate::placement::sources::WordState;

/// A change carried out, or not and why.
pub(crate) type Verdict = Result<VoiceAction, NotCarriedOut>;

/// The command's words a change is judged by: its phrase's part, words and language, and the
/// part whose text came later when it is judged again on that part alone.
#[derive(Clone, Copy)]
struct Said<'a> {
    /// The command's part.
    part: PartNo,
    /// The words of its phrase.
    words: &'a [&'a str],
    /// The language it was said in.
    language: &'a Language,
    /// The part not heard whose text came later.
    late: Option<PartNo>,
}

impl Said<'_> {
    /// The words in a range.
    fn range(&self, range: WordRange) -> Vec<&str> {
        let start = usize::try_from(range.start).unwrap_or(usize::MAX);
        let end = usize::try_from(range.end).unwrap_or(usize::MAX);
        self.words
            .get(start..end)
            .map(<[&str]>::to_vec)
            .unwrap_or_default()
    }
}

impl Stepper<'_> {
    /// What a spoken change in this phrase does, with the command said; `None` when the phrase
    /// is no change, and is words or another command.
    pub(crate) fn change_verdict(
        &self,
        phrase: &Phrase,
        disputed: bool,
    ) -> Option<(VoiceCommand, Verdict)> {
        let language = self.settings.language(&phrase.language)?;
        let words = words_of(phrase.text.as_str());
        let said = Said {
            part: phrase.part,
            words: &words,
            language,
            late: None,
        };
        self.verdict_of(said, disputed)
    }

    /// Judges the command said; `late` is the part whose text came later, when the change waited
    /// on it and is judged again on that part alone.
    fn verdict_of(&self, said: Said<'_>, disputed: bool) -> Option<(VoiceCommand, Verdict)> {
        let text = said.words.join(" ");
        match said.language.command(&text) {
            Some(VoiceCommand::UndoLast) => {
                return Some((VoiceCommand::UndoLast, self.undo_verdict(said)));
            }
            Some(_) => return None,
            None => {}
        }
        let matched = said.language.pattern(&text).filter(|_| !disputed)?;
        match matched.command {
            VoiceCommand::CorrectLast => {
                let verdict = self.correct_last_verdict(said, matched.first)?;
                Some((VoiceCommand::CorrectLast, verdict))
            }
            VoiceCommand::Change => {
                let verdict = self.change_verdict_of(said, &matched)?;
                Some((VoiceCommand::Change, verdict))
            }
            VoiceCommand::UndoLast | VoiceCommand::NextRow | VoiceCommand::GoTo => None,
        }
    }

    /// The phrase before the command, not undone.
    fn phrase_before(&self, part: PartNo) -> Option<PartNo> {
        let phrases = self.durable.phrases.iter().rev();
        phrases.copied().find(|phrase| *phrase < part)
    }

    /// The nearest part before the command, after the phrase before it, that was not heard or
    /// never arrived: a change never reaches past it.
    fn gap_before(&self, part: PartNo) -> Option<PartNo> {
        let gap = self.durable.unheard.range(..part).next_back().copied()?;
        match self.phrase_before(part) {
            Some(before) if before > gap => None,
            Some(_) | None => Some(gap),
        }
    }

    /// "scratch that": the phrase before; it waits when a part not heard stands between.
    fn undo_verdict(&self, said: Said<'_>) -> Verdict {
        if said.late.is_some() {
            return Ok(VoiceAction::UndoLast);
        }
        if let Some(missing_part) = self.gap_before(said.part) {
            return Err(NotCarriedOut::TargetUnknown { missing_part });
        }
        Ok(VoiceAction::UndoLast)
    }

    /// "no, <word>": one heard decisive word for the decisive word of the phrase before. `None`
    /// when the words are no correction ("no crack"): they stay words.
    fn correct_last_verdict(&self, said: Said<'_>, with: WordRange) -> Option<Verdict> {
        let heard = said.range(with);
        let [word] = heard.as_slice() else {
            return None;
        };
        if !said.language.is_decisive(word) {
            return None;
        }
        let before = match said.late {
            Some(late) => late,
            None => {
                if let Some(missing_part) = self.gap_before(said.part) {
                    return Some(Err(NotCarriedOut::TargetUnknown { missing_part }));
                }
                self.phrase_before(said.part)?
            }
        };
        self.correct_in(before, said.part, with)
    }

    /// The correction of the last decisive word of phrase `before`.
    fn correct_in(&self, before: PartNo, part: PartNo, with: WordRange) -> Option<Verdict> {
        let board = &self.durable.board;
        let keys = self.reading_of(before);
        let last = keys
            .into_iter()
            .rev()
            .find(|key| is_decisive(board, *key))?;
        let (persons, asked) = board.reserved_words();
        if persons.contains(&last) || asked.contains(&last) {
            return None;
        }
        Some(Ok(VoiceAction::Correct {
            command: VoiceCommand::CorrectLast,
            target: one_word(last)?,
            with: Span {
                source: Source::Part(part),
                words: with,
            },
        }))
    }

    /// "change <a> to <b>": the words `a` in the recent phrases, newest first, never past a part
    /// not heard; `late`: in that part alone.
    fn change_verdict_of(&self, said: Said<'_>, matched: &Matched) -> Option<Verdict> {
        let language = said.language;
        let wanted: Vec<String> = said
            .range(matched.first)
            .iter()
            .map(|word| language.compared_form(word))
            .collect();
        let reach = usize::try_from(CORRECTION_REACH_PHRASES.default).unwrap_or(usize::MAX);
        let gap = match said.late {
            Some(_) => None,
            None => self.durable.unheard.range(..said.part).next_back().copied(),
        };
        let parts: Vec<PartNo> = match said.late {
            Some(late) => vec![late],
            None => {
                let before = self.durable.phrases.iter().rev().copied();
                let after_gap = before
                    .filter(|phrase| *phrase < said.part && gap.is_none_or(|gap| *phrase > gap));
                after_gap.take(reach).collect()
            }
        };
        let with = Span {
            source: Source::Part(said.part),
            words: matched.second,
        };
        let found = parts
            .iter()
            .find_map(|part| self.last_occurrence(*part, &wanted, language));
        if let Some(target) = found {
            let command = VoiceCommand::Change;
            return Some(Ok(VoiceAction::Correct {
                command,
                target,
                with,
            }));
        }
        let reached_gap = parts.len() < reach;
        let gap = gap.filter(|_| reached_gap);
        gap.map(|missing_part| Err(NotCarriedOut::TargetUnknown { missing_part }))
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
        let length = wanted.len();
        let starts = (0..=keys.len().saturating_sub(length)).rev();
        starts.filter(|_| length > 0).find_map(|start| {
            let run = keys.get(start..start.checked_add(length)?)?;
            let reads = run
                .iter()
                .map(|key| compared(board, *key, language))
                .eq(wanted.iter().cloned().map(Some));
            let free = run
                .iter()
                .all(|key| !persons.contains(key) && !asked.contains(key));
            (reads && free).then(|| run_span(run)).flatten()
        })
    }

    /// The text of a part not heard, come later. A spoken change waiting on the part is carried
    /// out on it, or, when it still cannot be, says why.
    pub fn on_late_text(&mut self, part: PartNo, text: &Spoken) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if text.char_count() > self.settings.limits().answer_chars_max {
            let limit = "answer_chars_max";
            return self.answer(Answer::Refused(Refused::OverLimit { limit }));
        }
        if text.as_str().trim().is_empty() || !self.durable.unheard.contains(&part) {
            let rule = "late text has words, for a part not heard";
            return self.answer(Answer::Refused(Refused::Conflict { rule }));
        }
        self.emit(EventKind::LateText {
            part,
            text: text.clone(),
        });
        let waiting: Vec<PartNo> = self
            .durable
            .board
            .unmade
            .values()
            .filter(|change| change.reason.waits_for() == Some(part))
            .map(|change| change.part)
            .collect();
        for command_part in waiting {
            self.carry_out_late(command_part, part);
        }
        self.work.place_needed = true;
        self.answer(Answer::Taken);
    }

    /// Carries out the change of `command_part` on the part whose text came later.
    fn carry_out_late(&mut self, command_part: PartNo, late: PartNo) {
        let Some(change) = self.durable.board.unmade.get(&command_part).cloned() else {
            return;
        };
        let verdict = self.late_verdict(command_part, late);
        match verdict {
            Some((VoiceCommand::UndoLast, Ok(VoiceAction::UndoLast))) => {
                let command = VoiceCommand::UndoLast;
                if words_taken(self.durable, command_part, command).is_none() {
                    self.emit(EventKind::Spoken {
                        part: command_part,
                        command,
                    });
                }
                self.undo_phrase(late);
                self.undo_phrase(command_part);
            }
            Some((_, Ok(action))) => self.obey(command_part, action),
            Some((command, Err(reason))) => self.emit(EventKind::NotCarriedOut(UnmadeChange {
                part: command_part,
                command,
                reason,
            })),
            None => self.emit(EventKind::NotCarriedOut(UnmadeChange {
                reason: NotCarriedOut::NoTarget,
                ..change
            })),
        }
    }

    /// The change of `command_part` judged again on the part `late` alone, when every word of
    /// its phrase is still live.
    fn late_verdict(&self, command_part: PartNo, late: PartNo) -> Option<(VoiceCommand, Verdict)> {
        let text = self.durable.board.sources.get(Source::Part(command_part))?;
        let all_live = (0..text.len()).all(|word| text.state(word) == Some(WordState::Live));
        let language = self.settings.language(&text.language)?;
        let words: Vec<&str> = text.words.iter().map(Spoken::as_str).collect();
        let said = Said {
            part: command_part,
            words: &words,
            language,
            late: Some(late),
        };
        all_live.then(|| self.verdict_of(said, false)).flatten()
    }
}

/// True when the word is marked decisive in its source.
fn is_decisive(board: &crate::placement::board::Board, (source, index): WordKey) -> bool {
    let text = board.sources.get(source);
    let marks = text.map(|text| text.decisive.as_slice()).unwrap_or(&[]);
    usize::try_from(index)
        .ok()
        .and_then(|index| marks.get(index).copied())
        .unwrap_or(false)
}

/// A word's compared form in a language.
fn compared(
    board: &crate::placement::board::Board,
    (source, index): WordKey,
    language: &Language,
) -> Option<String> {
    let text = board.sources.get(source)?;
    let word = text.words.get(usize::try_from(index).ok()?)?;
    Some(language.compared_form(word.as_str()))
}
