//! The dictation: one command in, one step out. Start it from checked settings, or rebuild it
//! from its events after a crash. A broken rule of the core's own ends this dictation only: its
//! state goes back to the last good step and every later command answers with the fault.

use std::sync::Arc;

use crate::base::fault::InternalFault;
use crate::base::units::{Epoch, PartNo, SampleOffset, Samples, Seq, TimeMs};
use crate::dictation::durable::Durable;
use crate::dictation::stepper::Stepper;
use crate::dictation::work::{Resolution, Work};
use crate::encoding::writer::Encoder;
use crate::model::command::Command;
use crate::model::event::{Event, EventKind};
use crate::model::outcome::Answer;
use crate::model::settings::Settings;
use crate::model::step::{Note, Step};
use crate::placement::accounting::{Tally, tally};
use crate::placement::board::Board;
use crate::sound::store::SoundStore;

/// One dictation.
#[derive(Debug)]
pub struct Dictation {
    durable: Durable,
    work: Work,
    settings: Arc<Settings>,
    log: Vec<Event>,
    broken: Option<InternalFault>,
    armed: Option<&'static str>,
}

impl Dictation {
    /// Starts a dictation. Its room for sound is bounded now and made as sound comes.
    #[must_use]
    pub fn start(settings: Settings, at: TimeMs) -> (Dictation, Step) {
        let settings = Arc::new(settings);
        let work = Work::new(SoundStore::new(&settings));
        let mut dictation = Dictation {
            durable: Durable::default(),
            work,
            settings,
            log: Vec::new(),
            broken: None,
            armed: None,
        };
        let kind = EventKind::Started(Box::new((*dictation.settings).clone()));
        let step = dictation.run(at, |stepper| stepper.emit(kind));
        (dictation, step)
    }

    /// Rebuilds a dictation from its events after a crash. The client then sends again the
    /// sound of every part not committed, as the step's notes say.
    ///
    /// The journal is checked as it is replayed, and its word accounting after it: a journal
    /// that breaks a rule is refused. A finished dictation is rebuilt finished, with no new
    /// event. Words not placed yet are placed again: a placement under way was lost.
    pub fn rebuild(events: Vec<Event>, at: TimeMs) -> Result<(Dictation, Step), InternalFault> {
        let durable = Durable::replay(&events)?;
        let _tally = tally(&durable.board)?;
        let settings = durable.settings.clone().ok_or(InternalFault {
            rule: "started-first",
        })?;
        let work = Work::new(SoundStore::new(&settings));
        let finished = durable.finished;
        let mut dictation = Dictation {
            durable,
            work,
            settings,
            log: events,
            broken: None,
            armed: None,
        };
        if finished {
            return Ok((dictation, Step::new(Answer::AlreadyHad)));
        }
        let epoch = Epoch(dictation.durable.epoch.0.saturating_add(1));
        let step = dictation.run(at, |stepper| {
            stepper.emit(EventKind::Rebuilt { epoch });
            let part = stepper.durable.next_commit;
            stepper.note(Note::SendAgainFrom {
                part,
                offset: Samples(0),
            });
            stepper.work.place_needed = stepper.durable.board.sources.iter().next().is_some();
        });
        Ok((dictation, step))
    }

    /// Takes one command and returns everything it caused.
    pub fn step(&mut self, at: TimeMs, command: &Command) -> Step {
        self.run(at, |stepper| stepper.dispatch(command))
    }

    /// Runs one step: the command, then the dictation's own progress, then the checks.
    fn run(&mut self, at: TimeMs, command: impl FnOnce(&mut Stepper<'_>)) -> Step {
        if let Some(fault) = self.broken {
            return Step::new(Answer::Fault(fault));
        }
        let now = if at > self.work.now {
            at
        } else {
            self.work.now
        };
        self.work.now = now;
        let mut stepper = Stepper {
            durable: &mut self.durable,
            work: &mut self.work,
            settings: Arc::clone(&self.settings),
            now,
            step: Step::new(Answer::Taken),
            fault: None,
        };
        command(&mut stepper);
        stepper.advance();
        stepper.step.next_deadline = stepper.next_deadline();
        let (step, fault) = (stepper.step, stepper.fault);
        let armed = self.armed.take().map(|rule| InternalFault { rule });
        let fault = fault.or(armed).or_else(|| self.check_after(&step));
        let step = match fault {
            None => {
                self.log.extend(step.events.iter().cloned());
                step
            }
            Some(fault) => self.break_down(fault),
        };
        self.follow_settings();
        step
    }

    /// Takes the settings of the durable state, which a field added changes.
    fn follow_settings(&mut self) {
        if let Some(settings) = &self.durable.settings {
            if !Arc::ptr_eq(settings, &self.settings) {
                self.settings = Arc::clone(settings);
            }
        }
    }

    /// The problems `Command::AddField` would meet with this field, every one at once; empty
    /// when the field would be added. Nothing changes.
    #[must_use]
    pub fn check_field(
        &self,
        field: &crate::model::layout::FieldDraft,
    ) -> Vec<crate::model::problem::SettingsProblem> {
        self.settings.with_field(field).err().unwrap_or_default()
    }

    /// Checks the word accounting after a step that changed the board.
    ///
    /// Only steps that change who holds words are counted: a new phrase only adds words, which
    /// cannot break the accounting. So the check costs no more than the placement it follows,
    /// and nothing at all for sound, cuts, ticks and phrases.
    fn check_after(&self, step: &Step) -> Option<InternalFault> {
        let changes_holders = step.events.iter().any(|event| {
            matches!(
                event.kind,
                EventKind::Placed(_)
                    | EventKind::Undone { .. }
                    | EventKind::Edited { .. }
                    | EventKind::Answered { .. }
                    | EventKind::Asked(_)
                    | EventKind::Rebuilt { .. }
                    | EventKind::Corrected { .. }
                    | EventKind::LateText { .. }
            )
        });
        if !changes_holders {
            return None;
        }
        tally(&self.durable.board).err()
    }

    /// Goes back to the last good state and refuses everything from now on.
    fn break_down(&mut self, fault: InternalFault) -> Step {
        self.durable = Durable::replay(&self.log).unwrap_or_default();
        self.broken = Some(fault);
        Step::new(Answer::Fault(fault))
    }

    /// A test hook: the next step does its work and then breaks a rule named `rule`, so that
    /// the roll-back to the last good state can be shown. Nothing outside the core can make a
    /// step break a rule; a host never calls this.
    #[doc(hidden)]
    pub fn arm_fault_for_tests(&mut self, rule: &'static str) {
        self.armed = Some(rule);
    }

    /// Every event so far.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.log
    }

    /// The events after `seq`, to send again after a lost connection. Found by halving, as
    /// the events are in order: the cost does not grow with the dictation (REQ-PERF-003).
    #[must_use]
    pub fn events_after(&self, seq: Seq) -> &[Event] {
        let from = self.log.partition_point(|event| event.seq <= seq);
        self.log.get(from..).unwrap_or(&[])
    }

    /// The canonical encoding of every event so far.
    #[must_use]
    pub fn encoded(&self) -> Encoder {
        let mut out = Encoder::new();
        out.list(&self.log);
        out
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The heard words, items and questions: what a placer reads.
    #[must_use]
    pub fn board(&self) -> &Board {
        &self.durable.board
    }

    /// The durable state, to compare a rebuilt dictation with the live one.
    #[must_use]
    pub fn durable(&self) -> &Durable {
        &self.durable
    }

    /// Where every word is.
    pub fn tally(&self) -> Result<Tally, InternalFault> {
        crate::placement::accounting::tally(&self.durable.board)
    }

    /// Sound held that is not heard yet.
    #[must_use]
    pub fn kept_sound(&self) -> Samples {
        self.work.sound.kept()
    }

    /// The next part to be committed.
    #[must_use]
    pub fn next_commit(&self) -> PartNo {
        self.durable.next_commit
    }

    /// Where a speaker that comes in goes on: the part after every part seen or committed, and
    /// the sample after the sound of every part held, being heard, heard or committed. A speaker
    /// that takes over numbers its parts from here, never sharing one with the speaker before.
    #[must_use]
    pub fn next_free(&self) -> (PartNo, SampleOffset) {
        let committed = self.durable.next_commit;
        let part = self
            .work
            .highest_seen
            .map_or(committed, |seen| seen.next().max(committed));
        let held = self.work.sound.held().map(|slot| {
            let length = slot.length.unwrap_or(Samples(slot.covered.end()));
            slot.start.plus(length)
        });
        let heard = self
            .work
            .hearings
            .values()
            .map(|work| work.start.plus(work.length));
        let done = self.work.done.values().map(|resolution| match resolution {
            Resolution::Heard(phrase, _) => phrase.start.plus(phrase.length),
            Resolution::NotHeard(not_heard) => not_heard.start.plus(not_heard.length),
            Resolution::Discarded => None,
        });
        let reserved = self.work.reserved.values().map(|held| Some(held.end));
        let start = held
            .chain(heard)
            .chain(done)
            .chain(reserved)
            .flatten()
            .fold(self.durable.last_end, Ord::max);
        (part, start)
    }

    /// True once nothing more follows.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.durable.finished
    }

    /// The fault that ended this dictation, if one did.
    #[must_use]
    pub fn fault(&self) -> Option<InternalFault> {
        self.broken
    }

    /// Parts being heard, or heard and waiting for their turn, in spoken order.
    pub(crate) fn parts_in_hand(&self) -> Vec<PartNo> {
        let hearings = self.work.hearings.keys();
        let mut parts: Vec<PartNo> = hearings.chain(self.work.done.keys()).copied().collect();
        parts.sort_unstable();
        parts
    }

    /// The highest part whose sound or cut was seen since the last start or rebuild.
    pub(crate) fn highest_seen(&self) -> Option<PartNo> {
        self.work.highest_seen
    }

    /// Wishes awaited now: hearings, live words and placement.
    #[must_use]
    pub fn waiting(&self) -> usize {
        let hearings: usize = self
            .work
            .hearings
            .values()
            .map(|work| work.hearing.waiting_count())
            .sum();
        let live = usize::from(self.work.live.is_some());
        hearings
            .saturating_add(live)
            .saturating_add(usize::from(self.work.place.is_some()))
    }
}

impl Stepper<'_> {
    /// Hands a command to its handler.
    fn dispatch(&mut self, command: &Command) {
        match command {
            Command::Sound(frame) => self.on_sound(frame),
            Command::Cut {
                part,
                part_start,
                length,
                voiced,
            } => self.on_cut((*part, *part_start), *length, *voiced),
            Command::Discard { part } => self.on_discard(*part),
            Command::Pause => self.on_pause(),
            Command::Unpause => self.on_unpause(),
            Command::Language { code } => self.on_language(code),
            Command::Focus(focus) => self.on_focus(focus),
            Command::Undo { part } => self.on_undo(*part),
            Command::Answer { question, reply } => self.on_answer(*question, reply),
            Command::Edited { items } => self.on_edited(items),
            Command::LateText { part, text } => self.on_late_text(*part, text),
            Command::Stop { next_part } => self.on_stop(*next_part),
            Command::Tick => self.answer(Answer::Taken),
            Command::Result { wish, answer } => self.on_result(*wish, answer),
            Command::PlaceAgain => self.on_place_again(),
            Command::AddField { field } => self.on_add_field(field),
            Command::Reserve {
                first,
                last,
                end,
                wait_ms,
            } => self.on_reserve((*first, *last), *end, *wait_ms),
        }
    }

    /// The dictation's own progress after a command.
    fn advance(&mut self) {
        if self.durable.finished {
            return;
        }
        self.expire_deadlines();
        let now = self.now;
        self.work
            .reserved
            .retain(|_, held| !held.until.has_come(now));
        self.cut_quiet_parts();
        self.start_hearings();
        self.escalate_disputes();
        self.ask_recognisers();
        self.finish_hearings();
        self.commit_in_order();
        self.ask_live();
        self.ask_placement();
        self.finish_if_done();
    }
}
