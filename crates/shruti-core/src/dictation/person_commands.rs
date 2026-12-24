//! Commands of the person: language, cursor, undo, answers and edits. What the person changed is
//! theirs (guarantee 9); each change moves the owner revision, so an older placement is refused.

use crate::base::units::{ItemId, PartNo, QuestionId};
use crate::dictation::stepper::Stepper;
use crate::model::command::Focus;
use crate::model::event::EventKind;
use crate::model::item::{Change, Item, Owner, Placement};
use crate::model::layout::FieldShape;
use crate::model::outcome::{Answer, Refused};
use crate::model::question::Reply;
use crate::model::words::{Source, Span, WordRange};

impl Stepper<'_> {
    /// Checks that the dictation takes commands of the person. `Err` carries the answer.
    pub(crate) fn person_gate(&self) -> Result<(), Answer> {
        if self.durable.finished {
            return Err(Answer::Refused(Refused::Finished));
        }
        if !self.has_room_for_new_work() {
            return Err(Answer::Refused(Refused::OverLimit {
                limit: "events_max",
            }));
        }
        Ok(())
    }

    /// Parts not seen yet are heard in another language.
    pub fn on_language(&mut self, code: &str) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if self.settings.language(code).is_none() {
            return self.answer(Answer::Refused(Refused::UnknownLanguage));
        }
        let from = self
            .work
            .highest_seen
            .map_or(self.durable.next_commit, PartNo::next);
        if self.durable.language_of(from) == code {
            return self.answer(Answer::AlreadyHad);
        }
        self.emit(EventKind::LanguageSet {
            from,
            code: code.to_owned(),
        });
        self.answer(Answer::Taken);
    }

    /// The person's cursor moved.
    pub fn on_focus(&mut self, focus: &Focus) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        if let Some(field) = &focus.field {
            let row_fits = match self.settings.layout().shape(field) {
                Some(FieldShape::Plain) => focus.row == 0,
                Some(FieldShape::InRows) => focus.row > 0,
                Some(FieldShape::Group) | None => false,
            };
            if !row_fits {
                return self.answer(Answer::Refused(Refused::UnknownField));
            }
        }
        if self.durable.focus == *focus {
            return self.answer(Answer::AlreadyHad);
        }
        self.emit(EventKind::FocusSet(focus.clone()));
        self.answer(Answer::Taken);
    }

    /// Takes a phrase out. The engine's items built from it go; the person's stay theirs.
    pub fn on_undo(&mut self, part: Option<PartNo>) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        let target = part.or_else(|| self.durable.phrases.last().copied());
        let Some(target) = target else {
            return self.answer(Answer::Refused(Refused::NothingToUndo));
        };
        if !self.durable.phrases.contains(&target) {
            let written = target < self.durable.next_commit;
            let answer = if written {
                Answer::AlreadyHad
            } else {
                Answer::Refused(Refused::NothingToUndo)
            };
            return self.answer(answer);
        }
        self.undo_phrase(target);
        self.answer(Answer::Taken);
    }

    /// Takes a phrase out: the engine's items built from it go, the person's stay theirs.
    pub(crate) fn undo_phrase(&mut self, target: PartNo) {
        let (engine, person) = self.durable.board.items_touching(target);
        self.emit(EventKind::Undone {
            part: target,
            kept: person,
        });
        self.remove_items(engine);
        self.refresh_disputes();
        self.work.place_needed = true;
    }

    /// Removes the engine's items in one placement.
    pub(crate) fn remove_items(&mut self, items: Vec<ItemId>) {
        if items.is_empty() {
            return;
        }
        let changes = items.into_iter().map(Change::Removed).collect();
        let revision = self.durable.placement_revision.next();
        self.emit(EventKind::Placed(Placement { revision, changes }));
    }

    /// The engine's items holding any of these words of a phrase: an answer that replaces the
    /// words takes them away, and their other words go back to "not placed".
    fn items_holding(&self, part: PartNo, words: WordRange) -> Vec<ItemId> {
        let source = Source::Part(part);
        let holds = |span: &Span| {
            span.source == source && span.words.start < words.end && span.words.end > words.start
        };
        let engine = self
            .durable
            .board
            .items
            .iter()
            .filter(|item| item.owner == Owner::Engine);
        engine
            .filter(|item| item.spans.iter().any(holds))
            .map(|item| item.id)
            .collect()
    }

    /// Brings the engine's items up to date with the questions still open: an item no longer
    /// touched by a closed question says so. Their text and place stay.
    fn refresh_disputes(&mut self) {
        let board = &self.durable.board;
        let engine = board
            .items
            .iter()
            .filter(|item| item.owner == Owner::Engine);
        let changes: Vec<Change> = engine
            .filter_map(|item| {
                let disputes = board.disputes_of(&item.spans);
                (disputes != item.disputes).then(|| {
                    Change::Replaced(Item {
                        disputes,
                        ..item.clone()
                    })
                })
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        let revision = self.durable.placement_revision.next();
        self.emit(EventKind::Placed(Placement { revision, changes }));
    }

    /// The person's reply to a question.
    pub fn on_answer(&mut self, question: QuestionId, reply: &Reply) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        let Some(open) = self.durable.board.questions.get(&question) else {
            let asked = question.0 < self.durable.board.questions_asked;
            let answer = if asked {
                Answer::AlreadyHad
            } else {
                Answer::Refused(Refused::UnknownQuestion)
            };
            return self.answer(answer);
        };
        if let Reply::Typed(text) = reply {
            if text.char_count() > self.settings.limits().answer_chars_max {
                let limit = "answer_chars_max";
                return self.answer(Answer::Refused(Refused::OverLimit { limit }));
            }
        }
        if let Reply::Choose(index) = reply {
            if usize::try_from(*index).map_or(true, |index| index >= open.options.len()) {
                return self.answer(Answer::Refused(Refused::Conflict {
                    rule: "choose an option",
                }));
            }
        }
        let replaced = match reply {
            Reply::Choose(0) | Reply::Dismiss => Vec::new(),
            Reply::Choose(_) | Reply::Typed(_) => self.items_holding(open.part, open.words),
        };
        self.emit(EventKind::Answered {
            question,
            reply: reply.clone(),
        });
        self.remove_items(replaced);
        self.refresh_disputes();
        self.work.place_needed = true;
        self.answer(Answer::Taken);
    }

    /// The person changed items: they are the person's from now on. Unknown ids were removed by
    /// a placement meanwhile and are passed over.
    pub fn on_edited(&mut self, items: &[ItemId]) {
        if let Err(answer) = self.person_gate() {
            return self.answer(answer);
        }
        let mut engine: Vec<ItemId> = items
            .iter()
            .copied()
            .filter(|id| {
                self.durable
                    .board
                    .items
                    .get(*id)
                    .is_some_and(|item| item.owner == Owner::Engine)
            })
            .collect();
        engine.sort_unstable();
        engine.dedup();
        if engine.is_empty() {
            return self.answer(Answer::AlreadyHad);
        }
        self.emit(EventKind::Edited { items: engine });
        self.work.place_needed = true;
        self.answer(Answer::Taken);
    }
}
