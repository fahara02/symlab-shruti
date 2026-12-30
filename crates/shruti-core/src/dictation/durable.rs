//! The durable state: everything that must survive a crash, changed only by applying events.
//! Rebuilding from the events gives the same state as the live run; the simulator checks this
//! at every step (guarantee 13). Rules are checked as each event is applied.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::base::fault::{InternalFault, ensure};
use crate::base::spoken::Spoken;
use crate::base::units::{Epoch, ItemId, PartNo, QuestionId, Revision, SampleOffset, Seq};
use crate::model::command::Focus;
use crate::model::event::{Event, EventKind};
use crate::model::item::Change;
use crate::model::phrase::{Missing, NotHeard, NotHeardReason, Phrase};
use crate::model::question::Reply;
use crate::model::settings::Settings;
use crate::model::words::{Source, Span};
use crate::placement::board::Board;
use crate::placement::marks::Marked;
use crate::placement::sources::WordState;

/// The state rebuilt from events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Durable {
    /// The settings; `None` before the first event.
    pub settings: Option<Arc<Settings>>,
    /// Rebuilds so far.
    pub epoch: Epoch,
    /// The number of the last event.
    pub last_seq: Seq,
    /// The next part to be committed.
    pub next_commit: PartNo,
    /// The end of the last committed part on the dictation's clock.
    pub last_end: SampleOffset,
    /// Parts with a phrase not undone, in the order spoken.
    pub phrases: Vec<PartNo>,
    /// Phrases written in all.
    pub phrases_written: u32,
    /// Language changes: from which part on, which code.
    pub languages: Vec<(PartNo, String)>,
    /// The person's cursor.
    pub focus: Focus,
    /// Sound is refused.
    pub paused: bool,
    /// Stop was received: the number after the last part.
    pub stopping: Option<PartNo>,
    /// Nothing more follows.
    pub finished: bool,
    /// Changes by the person: edits, undos, answers.
    pub owner_revision: Revision,
    /// The last placement's revision.
    pub placement_revision: Revision,
    /// Heard words, items and questions.
    pub board: Board,
    /// Why the core last left words not placed after placements were refused.
    pub left_not_placed: Option<crate::model::outcome::PlacementFault>,
    /// Parts that ended not heard (silence aside) or missing and whose text has not come later.
    /// A spoken change never reaches past one of them.
    pub unheard: BTreeSet<PartNo>,
}

impl Durable {
    /// Rebuilds the state from events, checking every rule on the way.
    pub fn replay(events: &[Event]) -> Result<Durable, InternalFault> {
        let mut durable = Durable::default();
        events.iter().try_for_each(|event| durable.apply(event))?;
        Ok(durable)
    }

    /// The language of a part: the last change at or before it.
    #[must_use]
    pub fn language_of(&self, part: PartNo) -> &str {
        let applying = self.languages.iter().rev().find(|(from, _)| *from <= part);
        applying.map_or("", |(_, code)| code.as_str())
    }

    /// Applies one event.
    pub fn apply(&mut self, event: &Event) -> Result<(), InternalFault> {
        self.check_order(event)?;
        self.last_seq = event.seq;
        match &event.kind {
            EventKind::Started(settings) => self.start(settings),
            EventKind::Rebuilt { epoch } => {
                ensure(epoch.0 > self.epoch.0, "epochs-grow")?;
                self.epoch = *epoch;
            }
            EventKind::Phrase(phrase) => self.commit_phrase(phrase)?,
            EventKind::NotHeard(not_heard) => self.commit_not_heard(not_heard)?,
            EventKind::Discarded { part } => self.commit(*part, None)?,
            EventKind::Missing(missing) => self.commit_missing(missing)?,
            EventKind::LanguageSet { from, code } => self.languages.push((*from, code.clone())),
            EventKind::FocusSet(focus) => self.focus = focus.clone(),
            EventKind::Paused => self.paused = true,
            EventKind::Unpaused => self.paused = false,
            EventKind::PlaceAsked => {}
            EventKind::FieldAdded(field) => self.add_field(field)?,
            EventKind::Undone { .. }
            | EventKind::Edited { .. }
            | EventKind::Placed(_)
            | EventKind::Asked(_)
            | EventKind::Answered { .. }
            | EventKind::Stopping { .. }
            | EventKind::Finished { .. }
            | EventKind::LeftNotPlaced { .. }
            | EventKind::Spoken { .. }
            | EventKind::Corrected { .. } => self.apply_person(&event.kind)?,
            EventKind::NotCarriedOut(change) => self.unmade(change)?,
            EventKind::LateText { part, text } => self.late_text(*part, text)?,
        }
        Ok(())
    }

    /// Checks that an event may come next: numbered without holes, started first and once,
    /// nothing after the end.
    fn check_order(&self, event: &Event) -> Result<(), InternalFault> {
        ensure(
            event.seq.0 == self.last_seq.0.saturating_add(1),
            "events-without-holes",
        )?;
        ensure(
            self.settings.is_some() || event.kind.tag() == 1,
            "started-first",
        )?;
        ensure(
            self.settings.is_none() || event.kind.tag() != 1,
            "started-once",
        )?;
        ensure(!self.finished, "nothing-after-finished")
    }

    /// Records a spoken change not carried out, whose phrase stays.
    fn unmade(&mut self, change: &crate::model::unmade::UnmadeChange) -> Result<(), InternalFault> {
        ensure(
            self.phrases.contains(&change.part),
            "unmade-change-of-a-phrase",
        )?;
        let _earlier = self.board.unmade.insert(change.part, change.clone());
        Ok(())
    }

    /// Applies the events of the person and of placement.
    fn apply_person(&mut self, kind: &EventKind) -> Result<(), InternalFault> {
        match kind {
            EventKind::Undone { part, .. } => {
                ensure(self.phrases.contains(part), "undo-a-phrase")?;
                self.phrases.retain(|phrase| phrase != part);
                self.board.withdraw(*part);
                self.mark(Marked::Part(*part));
                self.owner_revision = self.owner_revision.next();
            }
            EventKind::Edited { items } => {
                self.board.items.give_to_person(items);
                self.mark_items(items.iter().copied());
                self.owner_revision = self.owner_revision.next();
            }
            EventKind::Placed(placement) => {
                ensure(
                    placement.revision == self.placement_revision.next(),
                    "placements-in-order",
                )?;
                self.board.apply_changes(&placement.changes);
                self.mark_items(placement.changes.iter().map(|change| match change {
                    Change::Added(item) | Change::Replaced(item) => item.id,
                    Change::Removed(id) => *id,
                }));
                self.placement_revision = placement.revision;
            }
            EventKind::Asked(question) => self.board.ask(question),
            EventKind::Answered { question, reply } => self.apply_answer(*question, reply)?,
            EventKind::LeftNotPlaced { why } => self.left_not_placed = Some(*why),
            EventKind::Spoken { part, command } => self.take_trailing(*part, *command),
            EventKind::Corrected { target, with } => self.apply_correction(*target, *with)?,
            EventKind::Stopping { next_part } => self.stopping = Some(*next_part),
            EventKind::Finished { .. } => self.finished = true,
            EventKind::Started(_) | EventKind::Rebuilt { .. } | EventKind::Phrase(_) => {}
            EventKind::NotHeard(_) | EventKind::Discarded { .. } | EventKind::Missing(_) => {}
            EventKind::LanguageSet { .. } | EventKind::FocusSet(_) => {}
            EventKind::Paused | EventKind::Unpaused => {}
            EventKind::NotCarriedOut(_) | EventKind::LateText { .. } => {}
            EventKind::PlaceAsked | EventKind::FieldAdded(_) => {}
        }
        Ok(())
    }

    /// The text of a part not heard, come later: its words become the part's phrase, in the
    /// order spoken.
    fn late_text(
        &mut self,
        part: PartNo,
        text: &crate::base::spoken::Spoken,
    ) -> Result<(), InternalFault> {
        ensure(self.unheard.remove(&part), "late-text-of-a-part-not-heard")?;
        ensure(!text.as_str().trim().is_empty(), "late-text-has-words")?;
        self.board.add_phrase(part, text, false);
        self.mark(Marked::Part(part));
        let code = self.language_of(part).to_owned();
        self.mark_decisive(Source::Part(part), &code);
        let at = self.phrases.partition_point(|phrase| *phrase < part);
        self.phrases.insert(at, part);
        self.phrases_written = self.phrases_written.saturating_add(1);
        Ok(())
    }

    /// Adds a field to the layout of the settings, checked again as when it was added.
    fn add_field(&mut self, field: &crate::model::layout::FieldDraft) -> Result<(), InternalFault> {
        let rule = "field-added-checks";
        let settings = self.settings.as_ref().ok_or(InternalFault { rule })?;
        let wider = settings
            .with_field(field)
            .map_err(|_problems| InternalFault { rule })?;
        self.settings = Some(Arc::new(wider));
        Ok(())
    }

    /// Applies the person's reply to an open question.
    fn apply_answer(&mut self, question: QuestionId, reply: &Reply) -> Result<(), InternalFault> {
        ensure(
            self.board.questions.contains_key(&question),
            "answer-an-open-question",
        )?;
        let part = self.board.questions.get(&question).map(|open| open.part);
        let amendment = self.board.answer(question, reply);
        if let Some(part) = part {
            self.mark(Marked::Part(part));
        }
        if let (Some(source), Some(part)) = (amendment, part) {
            let code = self.language_heard(part);
            self.mark_decisive(source, &code);
        }
        self.owner_revision = self.owner_revision.next();
        Ok(())
    }

    /// The language a phrase was heard in: its own, which may differ from the language set for
    /// its part when the part was heard again in another language.
    fn language_heard(&self, part: PartNo) -> String {
        let source = self.board.sources.get(Source::Part(part));
        match source.map(|text| text.language.as_str()) {
            Some(code) if !code.is_empty() => code.to_owned(),
            Some(_) | None => self.language_of(part).to_owned(),
        }
    }

    /// Applies a spoken correction: the words of `target` are replaced by an amendment made of
    /// the heard words `with`, which keeps their place.
    fn apply_correction(&mut self, target: Span, with: Span) -> Result<(), InternalFault> {
        let live = self.board.sources.get(target.source).is_some_and(|text| {
            !text.persons
                && !target.words.is_empty()
                && (target.words.start..target.words.end)
                    .all(|word| text.state(word) == Some(WordState::Live))
        });
        ensure(live, "correct-live-words")?;
        ensure(
            matches!(with.source, Source::Part(_)),
            "correct-with-heard-words",
        )?;
        let before = self.reading_before(target);
        let amendment = self.board.correct(target, with);
        let source = amendment.ok_or(InternalFault {
            rule: "correct-with-heard-words",
        })?;
        let part = self.board.sources.get(source).and_then(|text| text.answers);
        if let Some(part) = part {
            self.mark(Marked::Part(part));
            let code = self.language_heard(part);
            self.mark_decisive(source, &code);
        }
        self.keep_was(source, before);
        self.owner_revision = self.owner_revision.next();
        Ok(())
    }

    /// The words a spoken change replaces, and whether one of them is decisive.
    fn reading_before(&self, target: Span) -> (Option<Spoken>, bool) {
        let was = self.board.sources.text_of(&[target]).map(Spoken::new);
        let decisive = self.board.sources.get(target.source).is_some_and(|text| {
            let start = usize::try_from(target.words.start).unwrap_or(usize::MAX);
            let length = usize::try_from(target.words.len()).unwrap_or(0);
            text.decisive
                .iter()
                .skip(start)
                .take(length)
                .any(|mark| *mark)
        });
        (was, decisive)
    }

    /// Keeps the words a spoken change replaced in its amendment, to be confirmed with both
    /// readings, when the old or the new words hold a decisive word.
    fn keep_was(&mut self, source: Source, (was, decisive): (Option<Spoken>, bool)) {
        if let Some(text) = self.board.sources.get_mut(source) {
            if decisive || text.decisive.iter().any(|mark| *mark) {
                text.was = was;
            }
        }
    }

    /// Records that the event being applied changed `marked` on the board.
    fn mark(&mut self, marked: Marked) {
        self.board.marks.mark(marked, self.last_seq);
    }

    /// Records that the event being applied changed these items: on the board, or taken off
    /// it. An id that was never an item is not marked.
    fn mark_items(&mut self, ids: impl Iterator<Item = ItemId>) {
        for id in ids {
            if id < self.board.items.next_id() {
                self.mark(Marked::Item(id));
            }
        }
    }

    /// Withdraws the words a spoken command takes besides its phrase (a command at the end of
    /// a phrase, the last sentence "scratch that" takes back), worked out again from the board.
    fn take_trailing(&mut self, part: PartNo, command: crate::model::form::VoiceCommand) {
        let taken = crate::dictation::trailing::words_taken(self, part, command);
        if let Some(span) = taken {
            if let Some(text) = self.board.sources.get_mut(span.source) {
                text.set_state(span.words, WordState::Withdrawn);
            }
            let phrase = match span.source {
                Source::Part(phrase) => Some(phrase),
                Source::Amendment(_) => self.board.sources.get(span.source).and_then(|t| t.answers),
            };
            if let Some(phrase) = phrase {
                self.mark(Marked::Part(phrase));
            }
            self.owner_revision = self.owner_revision.next();
        }
    }

    /// Marks the decisive words of a source in a language.
    fn mark_decisive(&mut self, source: Source, code: &str) {
        let language = self
            .settings
            .as_ref()
            .and_then(|settings| settings.language(code));
        let Some(language) = language else { return };
        if let Some(text) = self.board.sources.get_mut(source) {
            text.mark_decisive(|word| language.is_decisive(word));
            text.language = code.to_owned();
        }
    }

    /// Takes the settings of the first event.
    fn start(&mut self, settings: &Settings) {
        let code = settings.starting_language().to_owned();
        self.settings = Some(Arc::new(settings.clone()));
        self.languages.push((PartNo(0), code));
    }

    /// Commits the next part; `end` moves the end of the last committed sound.
    fn commit(&mut self, part: PartNo, end: Option<SampleOffset>) -> Result<(), InternalFault> {
        ensure(part == self.next_commit, "commit-in-spoken-order")?;
        self.next_commit = part.next();
        if let Some(end) = end {
            self.last_end = self.last_end.max(end);
        }
        Ok(())
    }

    /// Commits a phrase and its words.
    fn commit_phrase(&mut self, phrase: &Phrase) -> Result<(), InternalFault> {
        self.commit(phrase.part, phrase.start.plus(phrase.length))?;
        self.board
            .add_phrase(phrase.part, &phrase.text, phrase.doubt.lasts());
        self.mark_decisive(Source::Part(phrase.part), &phrase.language);
        if let Some(text) = self.board.sources.get_mut(Source::Part(phrase.part)) {
            text.times = phrase.times.clone();
        }
        self.phrases.push(phrase.part);
        self.mark(Marked::Part(phrase.part));
        self.phrases_written = self.phrases_written.saturating_add(1);
        Ok(())
    }

    /// Commits a part that could not be heard. Silence (`Unvoiced`) is not among the parts not
    /// heard: nothing was said there, so nothing waits on it.
    fn commit_not_heard(&mut self, not_heard: &NotHeard) -> Result<(), InternalFault> {
        self.commit(not_heard.part, not_heard.start.plus(not_heard.length))?;
        if not_heard.reason != NotHeardReason::Unvoiced {
            let _new = self.unheard.insert(not_heard.part);
        }
        Ok(())
    }

    /// Commits a run of parts that never arrived.
    fn commit_missing(&mut self, missing: &Missing) -> Result<(), InternalFault> {
        ensure(missing.last >= missing.part, "missing-run-in-order")?;
        let count = missing.last.0.saturating_sub(missing.part.0);
        (0..=count).try_for_each(|offset| {
            let part = PartNo(missing.part.0.saturating_add(offset));
            self.commit(part, None)?;
            let _new = self.unheard.insert(part);
            Ok(())
        })
    }
}
