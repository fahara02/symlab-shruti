//! One dictation in the hub, with the sessions attached to it. Commands of every session go into
//! the one dictation, one step at a time (the room is behind one lock). The events of each call
//! are written to the journal first; then the sender gets its answer and every session gets the
//! events, live words, notes and failures, in order. A session whose queue is full is closed as
//! too slow; the others and the dictation go on.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use shruti_core::{Answer, InternalFault, Note, PartNo, Readiness, Seq, Step, TimeMs};
use shruti_hear::Driver;

use crate::id::DictationId;
use crate::journal::details::Details;
use crate::journal::{Journal, Record};
use crate::message::{
    ClientCommand, ClientMessage, CloseReason, Refusal, SendError, ServerMessage,
};
use crate::observe::{Observe, Observed};
use crate::outbox::{self, Outbox, Pushed, SharedOutbox};
use crate::role::{Caller, Role};
use crate::settings::{HubSettings, Takeover};

mod committed;
mod handover;
mod messages;
mod speakers;

pub(crate) use committed::SharedView;
pub use handover::HANDOVER_WAIT_MS;
/// What a room needs from the hub for one call.
pub(crate) struct Context<'a> {
    /// The journal.
    pub(crate) journal: &'a Mutex<Box<dyn Journal>>,
    /// The moment now.
    pub(crate) now: TimeMs,
    /// The hub's settings.
    pub(crate) settings: &'a HubSettings,
    /// The host's watcher.
    pub(crate) observe: &'a Arc<dyn Observe>,
    /// News of committed events, for the host's waiting pulls.
    pub(crate) news: &'a crate::news::News,
}

/// A session as the room knows it.
struct Member {
    role: Role,
    caller: Caller,
    outbox: SharedOutbox,
    /// It hands over when another speaker takes over (`handsOver`).
    hands_over: bool,
    /// A replaced speaker back to send what the hub holds for it, and nothing else.
    late: bool,
}

/// One dictation and its sessions.
pub(crate) struct Room {
    id: DictationId,
    driver: Driver,
    members: BTreeMap<u64, Member>,
    next_member: u64,
    alone_since: Option<TimeMs>,
    resend: Option<Note>,
    ended: Option<CloseReason>,
    observe: Arc<dyn Observe>,
    readiness: Readiness,
    /// The lease of the dictation's speaker: given in its welcome, it resumes that speaker.
    lease: Option<String>,
    /// The last event the host stored (its ack).
    acked: Seq,
    /// When it ended, waiting for the host's acks.
    done_at: Option<TimeMs>,
    /// Leases given so far; the next is numbered after them. A lease tells this speaker from a
    /// stale connection of the same caller, so a number is enough: it is not a secret.
    leases: u64,
    /// A speaker waiting for its welcome while the one it replaces hands over.
    pending: Option<handover::Pending>,
    /// What is held for a speaker replaced before it sent everything.
    held: Option<handover::Held>,
    /// The speaker's part with sound and no cut yet, and when its last sound came.
    open: (Option<PartNo>, TimeMs),
    /// Its details: given when it opened, and the host's notes since; kept beside the journal.
    details: Details,
    /// Its events after the host's ack, for the host to read without this room's lock.
    view: SharedView,
    /// The last speakers of each part, sent again to a session that attaches.
    speakers: speakers::Kept,
}

/// A client that asks to attach.
#[derive(Clone, Copy)]
pub(crate) struct Joining<'a> {
    /// Who.
    pub(crate) caller: &'a Caller,
    /// With which role.
    pub(crate) role: Role,
    /// The last event it has.
    pub(crate) received: Seq,
    /// It asks to take the speaker from a speaker who is there.
    pub(crate) take_over: bool,
    /// The lease of the speaker it resumes.
    pub(crate) lease: Option<&'a str>,
    /// It hands over when another speaker takes over (`handsOver`).
    pub(crate) hands_over: bool,
}

/// A new session: its number in the room and its queue.
pub(crate) struct Attached {
    /// Its number.
    pub(crate) member: u64,
    /// Its queue.
    pub(crate) outbox: SharedOutbox,
}

/// The rule broken when the driver gives no step for a command.
const STEP_PER_COMMAND: &str = "driver-gives-a-step-per-command";

impl Room {
    /// A room around a dictation that was just started or rebuilt, with no session yet. The
    /// events of its first steps are journalled; a rebuild's note to send sound again is kept
    /// for the next speaker.
    pub(crate) fn new(
        id: DictationId,
        driver: Driver,
        first: Vec<Step>,
        context: &Context<'_>,
    ) -> Result<Room, Refusal> {
        let mut room = Room {
            id,
            driver,
            members: BTreeMap::new(),
            next_member: 0,
            alone_since: Some(context.now),
            resend: None,
            ended: None,
            observe: Arc::clone(context.observe),
            readiness: Readiness::default(),
            lease: None,
            leases: 0,
            acked: Seq(0),
            done_at: None,
            pending: None,
            held: None,
            open: (None, context.now),
            details: Details::default(),
            view: SharedView::default(),
            speakers: speakers::Kept::default(),
        };
        room.resend = first
            .iter()
            .flat_map(|step| step.notes.iter())
            .find(|note| matches!(note, Note::SendAgainFrom { .. }))
            .copied();
        room.publish(first, None, context);
        match room.ended {
            Some(_) => Err(Refusal::JournalFailed),
            None => Ok(room),
        }
    }

    /// Attaches a session after the events it has: its welcome, then the events after
    /// `received`, or a snapshot when they are too many or not known; a speaker also gets the
    /// note to send sound again after a rebuild.
    pub(crate) fn attach(
        &mut self,
        joining: Joining<'_>,
        context: &Context<'_>,
    ) -> Result<Attached, Refusal> {
        if self.ended.is_some() {
            return Err(Refusal::Gone);
        }
        if let Some(attached) = self.attach_late(&joining, context) {
            return Ok(attached);
        }
        if let Some(old) = self.make_room_for(&joining, context.settings)? {
            if self.hands_over(old, &joining) {
                return Ok(self.begin_handover(old, &joining, context));
            }
            self.close_member(old, CloseReason::Replaced);
        }
        Ok(self.join(&joining, context))
    }

    /// A new member after its welcome and catch-up: a speaker gets a lease.
    fn join(&mut self, joining: &Joining<'_>, context: &Context<'_>) -> Attached {
        let Joining {
            caller,
            role,
            received,
            ..
        } = *joining;
        let capacity = usize::try_from(context.settings.queue_messages_max).unwrap_or(usize::MAX);
        let outbox = Outbox::shared(capacity);
        {
            let mut queue = outbox::lock(&outbox);
            let lease = (role == Role::Speaker).then(|| self.lease_for(joining));
            let most = context.settings.resume_events_max;
            for message in self.catch_up((role, lease), received, most) {
                let _queued = queue.push(message);
            }
        }
        let member = self.next_member;
        self.next_member = member.saturating_add(1);
        let caller = caller.clone();
        let entry = Member {
            role,
            caller,
            outbox: outbox.clone(),
            hands_over: joining.hands_over,
            late: false,
        };
        let _none = self.members.insert(member, entry);
        self.observe.attached(role);
        self.alone_since = None;
        Attached { member, outbox }
    }

    /// Takes one message of a session into the dictation.
    pub(crate) fn command(
        &mut self,
        member: u64,
        message: ClientMessage,
        context: &Context<'_>,
    ) -> Result<Answer, SendError> {
        if let Some(reason) = self.ended {
            return Err(SendError::Closed(reason));
        }
        let role = self.role_of(member)?;
        if !role.may_send(&message.command) {
            self.send_to(member, ServerMessage::NotAllowed { ask: message.ask });
            return Err(SendError::NotAllowed { role });
        }
        if !self.screen(member, &message.command, context.now) {
            self.send_to(member, ServerMessage::NotAllowed { ask: message.ask });
            return Err(SendError::NotAllowed { role });
        }
        if matches!(message.command, ClientCommand::Sound(_)) {
            self.resend = None;
        }
        let steps = self.driver.command(&message.command.into_command());
        let answer = steps.first().map_or(
            Answer::Fault(InternalFault {
                rule: STEP_PER_COMMAND,
            }),
            |step| step.answer,
        );
        self.publish(steps, Some((member, message.ask, answer)), context);
        self.settle(context);
        match self.ended {
            Some(reason) => Err(SendError::Closed(reason)),
            None => Ok(answer),
        }
    }

    /// Sends a tick when a deadline has come.
    pub(crate) fn tick(&mut self, context: &Context<'_>) {
        self.settle(context);
        if self.ended.is_none() {
            let steps = self.driver.tick();
            if !steps.is_empty() {
                self.publish(steps, None, context);
            }
        }
    }

    /// When to tick next.
    pub(crate) fn next_deadline(&self) -> Option<TimeMs> {
        let waits = [
            self.pending.as_ref().map(|pending| pending.until),
            self.held.as_ref().map(|held| held.until),
        ];
        self.ended
            .is_none()
            .then(|| waits.into_iter().chain([self.driver.next_deadline()]))
            .and_then(|due| due.flatten().min())
    }

    /// Detaches a session that left: a speaker that handed over, a speaker waiting for its
    /// welcome, or one that came back to send what was held for it.
    pub(crate) fn detach(&mut self, member: u64, context: &Context<'_>) {
        if let Some(gone) = self.members.remove(&member) {
            outbox::lock(&gone.outbox).close(CloseReason::Left);
            self.observe.detached(gone.role);
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.member == member)
        {
            self.pending = None;
        }
        self.settle(context);
        self.note_if_alone(context.now);
    }

    /// Ends every session of this caller, with the host's reason when it gave one.
    pub(crate) fn revoke_for(&mut self, principal: &str, detail: Option<&str>, now: TimeMs) {
        let gone: Vec<u64> = self
            .members
            .iter()
            .filter(|(_number, member)| member.caller.named(principal))
            .map(|(number, _member)| *number)
            .collect();
        for number in gone {
            self.close_member_for(number, CloseReason::Revoked, detail.map(str::to_owned));
        }
        self.drop_pending(|caller| caller.named(principal), CloseReason::Revoked);
        self.note_if_alone(now);
    }

    /// Ends one session with a reason.
    pub(crate) fn close_member(&mut self, member: u64, reason: CloseReason) {
        self.close_member_for(member, reason, None);
    }

    /// Ends one session with a reason, and the host's own reason when it gave one.
    pub(crate) fn close_member_for(
        &mut self,
        member: u64,
        reason: CloseReason,
        detail: Option<String>,
    ) {
        if let Some(gone) = self.members.remove(&member) {
            self.observe.detached(gone.role);
            let notify = {
                let mut queue = outbox::lock(&gone.outbox);
                queue.close_for(reason, detail);
                queue.notify()
            };
            if let Some(notify) = notify {
                notify();
            }
        }
    }

    /// Ends every session with `goAway` as its last message: the hub drains. The dictation goes
    /// on (a hearing under way ends and is journalled) and waits for its clients.
    pub(crate) fn go_away(&mut self, retry_after_ms: u64, now: TimeMs) {
        if let Some(pending) = self.pending.take() {
            outbox::lock(&pending.outbox).go_away(retry_after_ms);
        }
        let members = std::mem::take(&mut self.members);
        for gone in members.into_values() {
            self.observe.detached(gone.role);
            let notify = {
                let mut queue = outbox::lock(&gone.outbox);
                queue.go_away(retry_after_ms);
                queue.notify()
            };
            if let Some(notify) = notify {
                notify();
            }
        }
        self.note_if_alone(now);
    }

    /// Ends the dictation: every session is closed with the reason.
    pub(crate) fn end(&mut self, reason: CloseReason) {
        let members: Vec<u64> = self.members.keys().copied().collect();
        for member in members {
            self.close_member(member, reason);
        }
        self.drop_pending(|_anyone| true, reason);
        self.ended = Some(reason);
    }

    /// When it expires: the hub's wait after its last session left; `None` while it has one.
    pub(crate) fn expires_at(&self, resume_ms: u64) -> Option<TimeMs> {
        self.alone_since
            .map(|since| TimeMs(since.0.saturating_add(resume_ms)))
    }

    /// Why it ended, once it has.
    pub(crate) const fn ended(&self) -> Option<CloseReason> {
        self.ended
    }

    /// The speaker's lease after `joining` became the speaker: the one it resumed, or a fresh one.
    fn lease_for(&mut self, joining: &Joining<'_>) -> String {
        if let Some(resumed) = joining
            .lease
            .filter(|lease| self.lease.as_deref() == Some(*lease))
        {
            return resumed.to_owned();
        }
        self.fresh_lease()
    }

    /// A new speaker's lease; the one before resumes nothing.
    fn fresh_lease(&mut self) -> String {
        self.leases = self.leases.saturating_add(1);
        let lease = format!("{}.{}", self.id.as_str(), self.leases);
        self.lease = Some(lease.clone());
        lease
    }

    /// Refuses a session over the limit, and a second speaker unless it may take over: the
    /// same speaker resuming with its lease; a hello that asks to take over, when the hub's
    /// `Takeover` allows it; the same caller resuming without a lease, under
    /// `Takeover::SameCaller` (1.0's rule); or any speaker, under 1.0's `speaker_takeover`. No
    /// speaker while a handover is under way. The speaker to be replaced, if any.
    fn make_room_for(
        &mut self,
        joining: &Joining<'_>,
        settings: &HubSettings,
    ) -> Result<Option<u64>, Refusal> {
        if joining.role == Role::Speaker && self.pending.is_some() {
            return Err(Refusal::SpeakerPresent);
        }
        let speaker = self
            .members
            .iter()
            .find(|(_number, member)| member.role == Role::Speaker && !member.late)
            .map(|(number, member)| (*number, member.caller == *joining.caller));
        let resuming = joining.received > Seq(0);
        let leased = joining
            .lease
            .is_some_and(|lease| self.lease.as_deref() == Some(lease));
        let asked = joining.take_over && settings.takeover != Takeover::Never;
        let same_caller = settings.takeover == Takeover::SameCaller && joining.lease.is_none();
        let replaced = match (joining.role, speaker) {
            (Role::Speaker, Some((speaker, same)))
                if leased
                    || asked
                    || settings.speaker_takeover
                    || (same_caller && same && resuming) =>
            {
                Some(speaker)
            }
            (Role::Speaker, Some(_)) => return Err(Refusal::SpeakerPresent),
            (Role::Speaker | Role::Editor | Role::Viewer, _) => None,
        };
        let staying = self
            .members
            .len()
            .saturating_add(usize::from(self.pending.is_some()))
            .saturating_sub(usize::from(replaced.is_some()));
        if u64::try_from(staying).unwrap_or(u64::MAX) >= settings.sessions_max {
            return Err(Refusal::OverLimit {
                limit: "sessions_max",
            });
        }
        Ok(replaced)
    }

    /// The role of a session that is still attached.
    fn role_of(&self, member: u64) -> Result<Role, SendError> {
        self.members
            .get(&member)
            .map(|entry| entry.role)
            .ok_or(SendError::Closed(CloseReason::Left))
    }

    /// Journals the events of the steps, then gives the sender its answer and every session
    /// what the steps hold. A journal that fails ends the dictation; nothing is shown.
    fn publish(
        &mut self,
        steps: Vec<Step>,
        answer: Option<(u64, u64, Answer)>,
        context: &Context<'_>,
    ) {
        let journalled = self.journal_steps(&steps, context).is_ok();
        self.observe.steps(&Observed {
            dictation: &self.id,
            settings: self.driver.dictation().settings(),
            steps: &steps,
            journalled,
        });
        if !journalled {
            self.end(CloseReason::JournalFailed);
            return;
        }
        self.show_host(context);
        if let Some((member, ask, answer)) = answer {
            self.send_to(member, ServerMessage::Answer { ask, answer });
        }
        let mut messages = messages::broadcast(steps);
        let readiness = self.driver.dictation().readiness();
        if readiness != self.readiness {
            self.readiness = readiness.clone();
            messages.push(ServerMessage::Readiness(Box::new(readiness)));
        }
        if !messages.is_empty() {
            self.send_to_all(&messages);
        }
        self.note_if_alone(context.now);
    }

    /// Writes one record of the steps' events, if they have any.
    fn journal_steps(&self, steps: &[Step], context: &Context<'_>) -> Result<(), ()> {
        let events: Vec<_> = steps.iter().flat_map(|step| step.events.clone()).collect();
        if events.is_empty() {
            return Ok(());
        }
        let record = Record {
            written_at: context.now,
            events,
        };
        let mut journal = context
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        journal
            .append(&self.id, &record.encode())
            .map_err(|_failed| ())
    }

    /// Queues one message for one session.
    fn send_to(&mut self, member: u64, message: ServerMessage) {
        self.deliver(member, std::slice::from_ref(&message));
    }

    /// Queues the messages for every session.
    fn send_to_all(&mut self, messages: &[ServerMessage]) {
        let members: Vec<u64> = self.members.keys().copied().collect();
        for member in members {
            self.deliver(member, messages);
        }
    }

    /// Queues messages for one session; a full queue closes it as too slow.
    fn deliver(&mut self, member: u64, messages: &[ServerMessage]) {
        let Some(entry) = self.members.get(&member) else {
            return;
        };
        let (pushed, notify) = {
            let mut queue = outbox::lock(&entry.outbox);
            let pushed = messages
                .iter()
                .map(|message| queue.push(message.clone()))
                .find(|pushed| *pushed != Pushed::Queued)
                .unwrap_or(Pushed::Queued);
            (pushed, queue.notify())
        };
        if let Some(notify) = notify {
            notify();
        }
        if pushed != Pushed::Queued {
            if let Some(gone) = self.members.remove(&member) {
                self.observe.detached(gone.role);
                if pushed == Pushed::Full {
                    self.observe.too_slow(gone.role);
                }
            }
        }
    }

    /// Starts the wait for a client when no session is left.
    fn note_if_alone(&mut self, now: TimeMs) {
        if self.members.is_empty() && self.alone_since.is_none() {
            self.alone_since = Some(now);
        }
    }
}

/// Locks a room. A panic inside a step would leave the dictation as the core left it, and the
/// core commits nothing of a step that breaks a rule.
pub(crate) fn lock(room: &Mutex<Room>) -> MutexGuard<'_, Room> {
    room.lock().unwrap_or_else(PoisonError::into_inner)
}
