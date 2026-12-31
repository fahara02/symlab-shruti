//! The messages of a session, both ways, as Rust values. Every transport (gRPC, WebSocket,
//! server-sent events with HTTP, plain HTTP) carries these same messages; `proto/shruti/v1` and
//! `docs/protocol.md` give their forms on the wire.

use shruti_core::{
    Answer, Board, Command, Event, Failure, Focus, Frame, ItemId, LiveWords, Note, PartNo,
    QuestionId, Readiness, Reply, SampleOffset, Samples, Seq,
};

use crate::id::DictationId;
use crate::role::Role;

/// A command a client may send. The hub sends ticks and the answers to wishes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClientCommand {
    /// Sound of a part.
    Sound(Frame),
    /// The part is complete with this many samples.
    Cut {
        /// The part.
        part: PartNo,
        /// The part's first sample on the dictation's clock.
        part_start: SampleOffset,
        /// Its length.
        length: Samples,
        /// The client's speech detector heard a voice in it; true when unknown.
        voiced: bool,
    },
    /// The part was no speech.
    Discard {
        /// The part.
        part: PartNo,
    },
    /// Sound is refused until unpause.
    Pause,
    /// Sound is taken again.
    Unpause,
    /// Parts not yet seen are heard in this language.
    Language {
        /// The language's code.
        code: String,
    },
    /// The person's cursor moved.
    Focus(Focus),
    /// Takes a phrase out; `None`: the last one.
    Undo {
        /// The phrase's part.
        part: Option<PartNo>,
    },
    /// The person's reply to a question.
    Answer {
        /// The question.
        question: QuestionId,
        /// The reply.
        reply: Reply,
    },
    /// The person changed these items.
    Edited {
        /// The items.
        items: Vec<ItemId>,
    },
    /// The dictation ends once the parts before `next_part` are done.
    Stop {
        /// The number after the last part the client sent.
        next_part: PartNo,
    },
}

impl ClientCommand {
    /// True for the person's commands, which an editor may send: language, focus, undo, answer
    /// and edited. Sound, cut, discard, pause, unpause and stop belong to the speaker.
    #[must_use]
    pub const fn is_persons(&self) -> bool {
        match self {
            ClientCommand::Language { .. }
            | ClientCommand::Focus(_)
            | ClientCommand::Undo { .. }
            | ClientCommand::Answer { .. }
            | ClientCommand::Edited { .. } => true,
            ClientCommand::Sound(_)
            | ClientCommand::Cut { .. }
            | ClientCommand::Discard { .. }
            | ClientCommand::Pause
            | ClientCommand::Unpause
            | ClientCommand::Stop { .. } => false,
        }
    }

    /// The core's command, unchanged.
    #[must_use]
    pub fn into_command(self) -> Command {
        match self {
            ClientCommand::Sound(frame) => Command::Sound(frame),
            ClientCommand::Cut {
                part,
                part_start,
                length,
                voiced,
            } => Command::Cut {
                part,
                part_start,
                length,
                voiced,
            },
            ClientCommand::Discard { part } => Command::Discard { part },
            ClientCommand::Pause => Command::Pause,
            ClientCommand::Unpause => Command::Unpause,
            ClientCommand::Language { code } => Command::Language { code },
            ClientCommand::Focus(focus) => Command::Focus(focus),
            ClientCommand::Undo { part } => Command::Undo { part },
            ClientCommand::Answer { question, reply } => Command::Answer { question, reply },
            ClientCommand::Edited { items } => Command::Edited { items },
            ClientCommand::Stop { next_part } => Command::Stop { next_part },
        }
    }
}

/// One message from a client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientMessage {
    /// A number the client chooses; the answer to this message carries it back.
    pub ask: u64,
    /// The command.
    pub command: ClientCommand,
}

/// What a hello may say besides its open or attach: whether it asks to take over the speaker,
/// and the lease of the speaker it resumes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct JoinOptions {
    /// Take the speaker from a speaker who is there (the hub's `Takeover` must allow it).
    pub take_over: bool,
    /// The lease a welcome gave this speaker, when it resumes.
    pub lease: Option<String>,
    /// This speaker hands over (`handsOver`): when another takes it over, the hub sends it
    /// [`ServerMessage::HandingOver`] and welcomes the new speaker once it has sent the rest of
    /// its sound and left, or after a bounded wait.
    pub hands_over: bool,
}

impl JoinOptions {
    /// Options that ask to take over.
    #[must_use]
    pub fn taking_over() -> JoinOptions {
        JoinOptions {
            take_over: true,
            lease: None,
            hands_over: false,
        }
    }

    /// Options that resume the speaker of this lease.
    #[must_use]
    pub fn resuming(lease: String) -> JoinOptions {
        JoinOptions {
            take_over: false,
            lease: Some(lease),
            hands_over: false,
        }
    }
}

/// How a client begins a session.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Hello {
    /// Open a new dictation from one of the host's profiles, attached with this role.
    Open {
        /// The profile's name.
        profile: String,
        /// The role.
        role: Role,
    },
    /// Attach to a dictation that exists, after the events the client already has.
    Attach {
        /// The dictation.
        dictation: DictationId,
        /// The role.
        role: Role,
        /// The last event the client has; `Seq(0)`: none.
        received: Seq,
    },
}

/// One message to a client.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ServerMessage {
    /// The first message of a session.
    Welcome {
        /// The dictation.
        dictation: DictationId,
        /// The session's role.
        role: Role,
        /// The number of the dictation's last event now.
        latest: Seq,
        /// For a speaker: its lease. Given back in a later hello (`JoinOptions::lease`), it
        /// resumes this speaker on a new connection, where nobody else may take over.
        lease: Option<String>,
        /// For a speaker: the part and the sample it goes on from, after every part the hub has
        /// seen (`Dictation::next_free`). A speaker that took over numbers its parts from here.
        next: Option<(PartNo, SampleOffset)>,
    },
    /// A numbered event. Every session gets every event of its dictation once, in order.
    Event(Event),
    /// The client asked for events the hub no longer sends one by one: start again from this
    /// board; the events after `latest` follow as usual.
    Snapshot {
        /// Items, questions and words as they stand.
        board: Box<Board>,
        /// The person's cursor as it stands.
        focus: Focus,
        /// The number of the last event the board holds.
        latest: Seq,
    },
    /// The core's answer to the client's message `ask`. Only the sender gets it.
    Answer {
        /// The message's number.
        ask: u64,
        /// The answer.
        answer: Answer,
    },
    /// The message `ask` is not allowed for the session's role; it changed nothing.
    NotAllowed {
        /// The message's number.
        ask: u64,
    },
    /// Live words of an open part. Not numbered and not sent again after a resume.
    Live(LiveWords),
    /// Something the client should know that is not an event, such as where to send sound again
    /// from after a rebuild.
    Note(Note),
    /// A fault of the world met during a step; the step went on.
    Failure(Failure),
    /// What stands between the dictation and its signature, as the core's
    /// `Dictation::readiness` says: sent when a session begins and whenever it changes, so that
    /// no client works it out for itself.
    Readiness(Box<Readiness>),
    /// To a speaker that hands over (`JoinOptions::hands_over`): another speaker takes over.
    /// Stop taking sound, send the rest of what you have (the open part cut where it ends), then
    /// leave; the new speaker is welcomed then, or after `wait_ms`, when what has not come is held
    /// for you (see [`crate::Takeover`]). Also the first message after the welcome of a replaced
    /// speaker that comes back with its lease to send what it kept.
    HandingOver {
        /// How long the hub waits, in milliseconds.
        wait_ms: u64,
    },
    /// Who spoke the words of a part, after its phrase (the hub's edge works it out when the
    /// host turns speakers on). Not numbered and not journalled; a session that attaches gets
    /// the last of each part again, after its events.
    Speakers(Box<crate::speakers::Speakers>),
    /// The last message of a session.
    Closed(CloseReason),
    /// The last message of a session, with the host's own reason for it (a withdrawn right, for
    /// example "consentWithdrawn"), when the host gave one.
    ClosedFor {
        /// Why, as the hub counts it.
        reason: CloseReason,
        /// The host's reason.
        detail: String,
    },
    /// The last message of a session: the hub is going away (a restart or a deploy, see
    /// [`crate::Hub::drain`]). Attach again to the same address after `retry_after_ms`, after
    /// the last event you have; this is not a failure, and kept sound stays kept.
    GoAway {
        /// How long to wait before attaching again, in milliseconds.
        retry_after_ms: u64,
    },
}

/// Why a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CloseReason {
    /// The client left.
    Left,
    /// The client did not read its messages fast enough and its queue filled. It may attach
    /// again from the last event it has.
    TooSlow,
    /// Another speaker took over the dictation.
    Replaced,
    /// The host withdrew the caller's right.
    Revoked,
    /// The dictation had no client for too long; it and its journal are gone.
    Expired,
    /// The journal could not be written; the dictation ended, as it could not be resumed.
    JournalFailed,
    /// The hub is draining before it stops: attach again after a moment (its last message was
    /// [`ServerMessage::GoAway`]).
    Draining,
}

/// Why a session was not begun. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    /// The host's hook does not allow it.
    NotAllowed,
    /// The host has no profile of that name.
    UnknownProfile,
    /// No such dictation: it never existed, ended or expired. Start a new one.
    Gone,
    /// The dictation has a speaker, and this hub does not let a second one take over.
    SpeakerPresent,
    /// A limit of the hub is reached.
    OverLimit {
        /// The limit's name.
        limit: &'static str,
    },
    /// No new id could be made.
    NoId,
    /// The journal could not be written.
    JournalFailed,
    /// The hub is draining before it stops and takes no new session: try again after a moment
    /// (`retry_after_ms`), at the same address.
    Draining {
        /// How long to wait before trying again, in milliseconds.
        retry_after_ms: u64,
    },
}

/// Why a message was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendError {
    /// The session's role may not send it; it changed nothing, and the session goes on.
    NotAllowed {
        /// The session's role.
        role: Role,
    },
    /// The session has ended.
    Closed(CloseReason),
}
