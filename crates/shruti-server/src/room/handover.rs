//! Handing the speaker over between devices without losing sound. A speaker that said it hands
//! over (`handsOver`) and is taken over by a hello that asks to is told `handingOver`; it stops
//! taking sound, sends the rest of what it has, and leaves. The new speaker's welcome waits until
//! then (at most [`HANDOVER_WAIT_MS`]), so it numbers its parts after everything the old one
//! sent. When the old speaker does not leave in time (it is offline, frozen or gone), the hub
//! holds its open part, the few parts after it and the sound it may still have
//! (`Command::Reserve`) for the hub's resume time, welcomes the new speaker after them, and ends
//! the old session as replaced. The replaced speaker that comes back with its lease may send
//! what the hub holds for it, and nothing else; once it leaves, the held parts it did not send
//! are discarded. Held parts that never come are missing, as any part that never arrived. The
//! hold and its end are journalled (`journal::hold`), so a new hub after a crash or a restart
//! holds the same parts again until the same moment, for the same lease.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use shruti_core::{
    Answer, Command, DurationMs, InternalFault, PartNo, SampleOffset, Samples, Seq, TimeMs,
};

use super::{Attached, Context, Joining, Member, Room, STEP_PER_COMMAND};
use crate::journal::hold::{Hold, HubRecord};
use crate::message::{ClientCommand, CloseReason, ServerMessage};
use crate::outbox::{self, Outbox, SharedOutbox};
use crate::role::{Caller, Role};

/// The longest the hub waits for a speaker that hands over before it welcomes the next.
pub const HANDOVER_WAIT_MS: u64 = 1_500;
/// Sound the hub holds beyond the time since the old speaker's last sound came, in ms: frames
/// in flight and its look-back.
const HOLD_MARGIN_MS: u64 = 1_000;
/// The longest silence of the old speaker counted for the sound held, in ms.
const HOLD_SILENCE_MAX_MS: u64 = 10_000;
/// The most parts held after the open part.
const HOLD_PARTS_AFTER_MAX: u64 = 3;

/// A speaker waiting for its welcome while the one it replaces hands over.
pub(crate) struct Pending {
    /// The speaker it replaces.
    pub(crate) old: u64,
    /// Its own number in the room.
    pub(crate) member: u64,
    /// Who.
    caller: Caller,
    /// The last event it has.
    received: Seq,
    /// It hands over in its turn.
    hands_over: bool,
    /// Its queue, empty until its welcome.
    pub(crate) outbox: SharedOutbox,
    /// When the wait ends.
    pub(crate) until: TimeMs,
    /// The hub's `resume_events_max`, for its catch-up.
    resume_events_max: u64,
}

/// What is held for a speaker replaced before it sent everything.
pub(crate) struct Held {
    /// The replaced speaker's lease: it comes back with it.
    lease: Option<String>,
    /// The first part held.
    first: PartNo,
    /// The last part held.
    last: PartNo,
    /// The sample after the held sound.
    end: SampleOffset,
    /// The part that had sound and no cut, when held.
    open: Option<PartNo>,
    /// When the hold ends.
    pub(crate) until: TimeMs,
    /// Parts the replaced speaker sent since it came back.
    used: BTreeSet<PartNo>,
    /// The replaced speaker, back.
    member: Option<u64>,
}

impl Room {
    /// Whether the speaker `old` hands over to `joining`: it said it would, and `joining` asks to
    /// take over (not the same speaker resuming with its lease).
    pub(super) fn hands_over(&self, old: u64, joining: &Joining<'_>) -> bool {
        let leased = joining.lease.is_some() && joining.lease == self.lease.as_deref();
        let willing = self
            .members
            .get(&old)
            .is_some_and(|member| member.hands_over);
        joining.role == Role::Speaker && joining.take_over && !leased && willing
    }

    /// Tells the old speaker to hand over; the new one waits for its welcome.
    pub(super) fn begin_handover(
        &mut self,
        old: u64,
        joining: &Joining<'_>,
        context: &Context<'_>,
    ) -> Attached {
        let capacity = usize::try_from(context.settings.queue_messages_max).unwrap_or(usize::MAX);
        let outbox = Outbox::shared(capacity);
        let member = self.next_member;
        self.next_member = member.saturating_add(1);
        self.pending = Some(Pending {
            old,
            member,
            caller: joining.caller.clone(),
            received: joining.received,
            hands_over: joining.hands_over,
            outbox: outbox.clone(),
            until: context.now.after(DurationMs(HANDOVER_WAIT_MS)),
            resume_events_max: context.settings.resume_events_max,
        });
        let wait_ms = HANDOVER_WAIT_MS;
        self.send_to(old, ServerMessage::HandingOver { wait_ms });
        Attached { member, outbox }
    }

    /// The replaced speaker back with its lease while the hub holds parts for it: attached to
    /// send them, told `handingOver` after its catch-up.
    pub(super) fn attach_late(
        &mut self,
        joining: &Joining<'_>,
        context: &Context<'_>,
    ) -> Option<Attached> {
        let held = self.held.as_ref()?;
        let back = joining.lease.is_some() && joining.lease == held.lease.as_deref();
        if joining.role != Role::Speaker || !back || held.member.is_some() {
            return None;
        }
        let (lease, until) = (held.lease.clone(), held.until);
        let capacity = usize::try_from(context.settings.queue_messages_max).unwrap_or(usize::MAX);
        let outbox = Outbox::shared(capacity);
        let most = context.settings.resume_events_max;
        let mut messages = self.catch_up((Role::Speaker, lease), joining.received, most);
        let wait_ms = until.0.saturating_sub(context.now.0);
        messages.push(ServerMessage::HandingOver { wait_ms });
        push_all(&outbox, messages);
        let member = self.next_member;
        self.next_member = member.saturating_add(1);
        let entry = Member {
            role: Role::Speaker,
            caller: joining.caller.clone(),
            outbox: outbox.clone(),
            hands_over: true,
            late: true,
        };
        let _none = self.members.insert(member, entry);
        if let Some(held) = self.held.as_mut() {
            held.member = Some(member);
        }
        self.observe.attached(Role::Speaker);
        self.alone_since = None;
        Some(Attached { member, outbox })
    }

    /// Whether a member may send this command now: a replaced speaker that came back sends only
    /// the sound, cuts and discards of the parts held for it, within the held sound. Notes the
    /// speaker's open part and when its sound came.
    pub(super) fn screen(&mut self, member: u64, command: &ClientCommand, now: TimeMs) -> bool {
        let Some(entry) = self.members.get(&member) else {
            return true;
        };
        let (role, late) = (entry.role, entry.late);
        if late {
            return self.held.as_mut().is_some_and(|held| held.takes(command));
        }
        if role == Role::Speaker {
            match command {
                ClientCommand::Sound(frame) => self.open = (Some(frame.part), now),
                ClientCommand::Cut { part, .. } | ClientCommand::Discard { part }
                    if self.open.0 == Some(*part) =>
                {
                    self.open.0 = None;
                }
                ClientCommand::Cut { .. }
                | ClientCommand::Discard { .. }
                | ClientCommand::Pause
                | ClientCommand::Unpause
                | ClientCommand::Language { .. }
                | ClientCommand::Focus(_)
                | ClientCommand::Undo { .. }
                | ClientCommand::Answer { .. }
                | ClientCommand::Edited { .. }
                | ClientCommand::Stop { .. } => {}
            }
        }
        true
    }

    /// Finishes what waits: a handover whose old speaker left or whose wait ended, and what is
    /// held for a replaced speaker that came back and left, or whose hold ended.
    pub(super) fn settle(&mut self, context: &Context<'_>) {
        if self.ended.is_some() {
            return;
        }
        let due = self.pending.as_ref().is_some_and(|pending| {
            !self.members.contains_key(&pending.old) || pending.until.has_come(context.now)
        });
        if due {
            self.finish_handover(context);
        }
        let gone = self.held.as_ref().is_some_and(|held| {
            held.member
                .is_some_and(|member| !self.members.contains_key(&member))
        });
        if gone {
            self.release_held(context);
        } else if self
            .held
            .as_ref()
            .is_some_and(|held| held.until.has_come(context.now))
        {
            // The core ended the hold too: what has not come is missing.
            self.held = None;
        }
    }

    /// Welcomes the waiting speaker. An old speaker still here did not hand over in time: what
    /// it may still have is held for it, and its session ends as replaced.
    fn finish_handover(&mut self, context: &Context<'_>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let timed_out = self.members.contains_key(&pending.old);
        let held = timed_out && self.hold_for_replaced(context);
        if timed_out {
            self.close_member(pending.old, CloseReason::Replaced);
        }
        self.observe.handed_over(timed_out);
        let lease = self.fresh_lease();
        if held && !self.journal_held(context) {
            close_queue(&pending.outbox, CloseReason::JournalFailed);
            return;
        }
        let most = pending.resume_events_max;
        let messages = self.catch_up((Role::Speaker, Some(lease)), pending.received, most);
        push_all(&pending.outbox, messages);
        let entry = Member {
            role: Role::Speaker,
            caller: pending.caller,
            outbox: pending.outbox,
            hands_over: pending.hands_over,
            late: false,
        };
        let _none = self.members.insert(pending.member, entry);
        self.observe.attached(Role::Speaker);
        self.alone_since = None;
    }

    /// Holds the old speaker's open part, a few parts after it and the sound it may still have
    /// (the time since its last sound came, and a margin), for the hub's resume time. Nothing is
    /// held for a speaker with no open part: it was not taking sound. Whether it held.
    fn hold_for_replaced(&mut self, context: &Context<'_>) -> bool {
        let (Some(first), sound_at) = self.open else {
            return false;
        };
        let dictation = self.driver.dictation();
        let (next, start) = dictation.next_free();
        let rate = u64::from(dictation.settings().sample_rate().0);
        let silence = context
            .now
            .0
            .saturating_sub(sound_at.0)
            .min(HOLD_SILENCE_MAX_MS);
        let held_ms = silence.saturating_add(HOLD_MARGIN_MS);
        let after = (held_ms / 1_000).min(HOLD_PARTS_AFTER_MAX);
        let after = u32::try_from(after).unwrap_or(0);
        let last = PartNo(first.0.saturating_add(after)).max(PartNo(next.0.saturating_sub(1)));
        let samples = Samples(held_ms.saturating_mul(rate) / 1_000);
        let end = start.plus(samples).unwrap_or(start);
        let wait_ms = context.settings.resume_ms();
        let command = Command::Reserve {
            first,
            last,
            end,
            wait_ms,
        };
        let taken = self.run(&command, context) == Answer::Taken;
        if taken {
            self.held = Some(Held {
                lease: self.lease.clone(),
                first,
                last,
                end,
                open: Some(first),
                until: context.now.after(DurationMs(wait_ms)),
                used: BTreeSet::new(),
                member: None,
            });
        }
        self.open.0 = None;
        taken
    }

    /// The replaced speaker came back and left: the held parts it did not send are discarded,
    /// and the hold ends (an open part it did not finish is cut at what arrived).
    fn release_held(&mut self, context: &Context<'_>) {
        let Some(held) = self.held.take() else {
            return;
        };
        let unused = (held.first.0..=held.last.0)
            .map(PartNo)
            .filter(|part| !held.used.contains(part) && held.open != Some(*part));
        for part in unused.collect::<Vec<_>>() {
            let _answer = self.run(&Command::Discard { part }, context);
        }
        let ends = Command::Reserve {
            first: held.first,
            last: held.last,
            end: held.end,
            wait_ms: 0,
        };
        let _answer = self.run(&ends, context);
        let released = HubRecord::Released { first: held.first };
        let _written = self.journal_own(&released, context);
    }

    /// Journals the hold just made, with the leases given so far; false when the journal failed,
    /// which ends the dictation.
    fn journal_held(&mut self, context: &Context<'_>) -> bool {
        let Some(held) = self.held.as_ref() else {
            return true;
        };
        let record = HubRecord::Held(Hold {
            lease: held.lease.clone(),
            first: held.first,
            last: held.last,
            end: held.end,
            until: held.until,
            leases: self.leases,
        });
        self.journal_own(&record, context)
    }

    /// Writes one record of the hub's own; false when the journal failed, which ends the
    /// dictation as a failed record of events does.
    fn journal_own(&mut self, record: &HubRecord, context: &Context<'_>) -> bool {
        let bytes = record.encode(context.now);
        let written = context
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .append(&self.id, &bytes)
            .is_ok();
        if !written {
            self.end(CloseReason::JournalFailed);
        }
        written
    }

    /// After a rebuild: holds again what the journal says was held, neither ended nor released,
    /// until the moment it was held until, so the replaced speaker comes back with its lease as
    /// before. The parts committed since are not held again. Leases go on after those given.
    pub(crate) fn hold_again(&mut self, records: Vec<HubRecord>, context: &Context<'_>) {
        let mut holds = BTreeMap::new();
        let mut latest = None;
        for record in records {
            match record {
                HubRecord::Held(hold) => {
                    self.leases = self.leases.max(hold.leases);
                    latest = Some(hold.first);
                    let _earlier = holds.insert(hold.first, hold);
                }
                HubRecord::Released { first } => {
                    let _ended = holds.remove(&first);
                }
            }
        }
        for hold in holds.into_values() {
            let is_latest = latest == Some(hold.first);
            self.hold_one_again(hold, is_latest, context);
        }
    }

    /// Holds one journalled hold again, if it has not ended; the latest is the room's own, which
    /// the replaced speaker may come back to.
    fn hold_one_again(&mut self, hold: Hold, latest: bool, context: &Context<'_>) {
        let first = hold.first.max(self.driver.dictation().next_commit());
        if hold.until.has_come(context.now) || first > hold.last {
            return;
        }
        let command = Command::Reserve {
            first,
            last: hold.last,
            end: hold.end,
            wait_ms: hold.until.0.saturating_sub(context.now.0),
        };
        if self.run(&command, context) == Answer::Taken && latest {
            self.held = Some(Held {
                lease: hold.lease,
                first,
                last: hold.last,
                end: hold.end,
                open: (first == hold.first).then_some(first),
                until: hold.until,
                used: BTreeSet::new(),
                member: None,
            });
        }
    }

    /// Runs one command of the hub's own and publishes its steps; its answer.
    fn run(&mut self, command: &Command, context: &Context<'_>) -> Answer {
        let steps = self.driver.command(command);
        let fault = Answer::Fault(InternalFault {
            rule: STEP_PER_COMMAND,
        });
        let answer = steps.first().map_or(fault, |step| step.answer);
        self.publish(steps, None, context);
        answer
    }

    /// Ends the session of the speaker waiting for its welcome, when `whose` it is.
    pub(super) fn drop_pending(&mut self, whose: impl Fn(&Caller) -> bool, reason: CloseReason) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| whose(&pending.caller))
        {
            if let Some(pending) = self.pending.take() {
                close_queue(&pending.outbox, reason);
            }
        }
    }
}

impl Held {
    /// Whether the replaced speaker may send this: sound, a cut or a discard of a held part,
    /// within the held sound. Notes the part as sent.
    fn takes(&mut self, command: &ClientCommand) -> bool {
        let within = |start: SampleOffset, length: u64| {
            start
                .0
                .checked_add(length)
                .is_some_and(|end| end <= self.end.0)
        };
        let (part, fits) = match command {
            ClientCommand::Sound(frame) => {
                let length = u64::try_from(frame.pcm.len()).unwrap_or(u64::MAX);
                let from = frame
                    .part_start
                    .plus(frame.offset)
                    .unwrap_or(SampleOffset(u64::MAX));
                (frame.part, within(from, length))
            }
            ClientCommand::Cut {
                part,
                part_start,
                length,
                ..
            } => (*part, within(*part_start, length.0)),
            ClientCommand::Discard { part } => (*part, true),
            ClientCommand::Pause
            | ClientCommand::Unpause
            | ClientCommand::Language { .. }
            | ClientCommand::Focus(_)
            | ClientCommand::Undo { .. }
            | ClientCommand::Answer { .. }
            | ClientCommand::Edited { .. }
            | ClientCommand::Stop { .. } => return false,
        };
        let held = part >= self.first && part <= self.last && fits;
        if held {
            let _new = self.used.insert(part);
        }
        held
    }
}

/// Closes the queue of a session not in the room, with a reason, and wakes its transport.
fn close_queue(outbox: &SharedOutbox, reason: CloseReason) {
    let notify = {
        let mut queue = outbox::lock(outbox);
        queue.close(reason);
        queue.notify()
    };
    if let Some(notify) = notify {
        notify();
    }
}

/// Queues messages for a session not in the room yet, and wakes its transport.
fn push_all(outbox: &SharedOutbox, messages: Vec<ServerMessage>) {
    let notify = {
        let mut queue = outbox::lock(outbox);
        for message in messages {
            let _queued = queue.push(message);
        }
        queue.notify()
    };
    if let Some(notify) = notify {
        notify();
    }
}
