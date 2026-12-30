//! The hub's messages in their gRPC form, and the client's messages read from theirs.

use shruti_core::{
    Answer, AnswerFault, Failure, FieldId, Focus, Frame, ItemId, LiveWords, Note, PartNo,
    QuestionId, Readiness, Refused, Reply, SampleOffset, Samples, Seq, Spoken, WishFailed,
};
use shruti_server::{
    ClientCommand, ClientMessage, CloseReason, Description, DictationId, Hello, Refusal, Role,
    ServerMessage,
};

use super::events::{event, placement_fault, snapshot, span};
use super::v1 as wire;
use super::v1::server_envelope::Message;
use crate::json::{ClientFrame, Greeting, ON_BEHALF_OF_CHARS_MAX};

/// A message of the hub.
#[must_use]
pub fn envelope(message: &ServerMessage) -> wire::ServerEnvelope {
    let message = match message {
        ServerMessage::Welcome {
            dictation,
            role,
            latest,
            ..
        } => Message::Welcome(wire::Welcome {
            dictation_id: dictation.as_str().to_owned(),
            role: role_of(*role).into(),
            latest_seq: latest.0,
        }),
        ServerMessage::Event(happened) => Message::Event(event(happened)),
        ServerMessage::Snapshot {
            board,
            focus,
            latest,
        } => Message::Snapshot(snapshot(board, focus, latest.0)),
        ServerMessage::Answer { ask, answer } => Message::Answer(answer_of(*ask, *answer)),
        ServerMessage::NotAllowed { ask } => Message::NotAllowed(wire::NotAllowed { ask: *ask }),
        ServerMessage::Live(live) => Message::Live(live_of(live)),
        ServerMessage::Note(note) => Message::Note(note_of(*note)),
        ServerMessage::Failure(failure) => Message::Failure(failure_of(*failure)),
        ServerMessage::Readiness(readiness) => Message::Readiness(readiness_of(readiness)),
        ServerMessage::Closed(reason) | ServerMessage::ClosedFor { reason, .. } => {
            Message::Closed(wire::Closed {
                reason: close_reason(*reason).into(),
            })
        }
        ServerMessage::GoAway { retry_after_ms } => Message::GoAway(wire::GoAway {
            retry_after_ms: *retry_after_ms,
        }),
        // No gRPC hello says `handsOver` yet, so no gRPC session is told to hand over.
        ServerMessage::HandingOver { .. } => return wire::ServerEnvelope { message: None },
        // A message added to shruti-server after this crate is sent as an empty envelope.
        _ => return wire::ServerEnvelope { message: None },
    };
    wire::ServerEnvelope {
        message: Some(message),
    }
}

/// What stands between the dictation and its signature, as the core says.
fn readiness_of(readiness: &Readiness) -> wire::Readiness {
    let ids = |ids: &[ItemId]| ids.iter().map(|id| id.0).collect::<Vec<u64>>();
    let parts = |parts: &[PartNo]| parts.iter().map(|part| part.0).collect::<Vec<u32>>();
    let run = |(first, last): (PartNo, PartNo)| wire::PartRun {
        first: first.0,
        last: last.0,
    };
    wire::Readiness {
        ready: readiness.ready,
        broken: readiness.broken,
        questions: readiness.questions.iter().map(|id| id.0).collect(),
        to_confirm: ids(&readiness.to_confirm),
        not_placed: readiness.not_placed.iter().map(span).collect(),
        shown_not_placed: ids(&readiness.shown_not_placed),
        instructions: ids(&readiness.instructions),
        not_heard: parts(&readiness.not_heard),
        missing: readiness.missing.iter().copied().map(run).collect(),
        being_heard: parts(&readiness.being_heard),
        awaited: readiness.awaited.map(run),
    }
}

/// The answer to a sync.
#[must_use]
pub const fn synced(ask: u64) -> wire::ServerEnvelope {
    wire::ServerEnvelope {
        message: Some(Message::Synced(wire::Synced { ask })),
    }
}

/// A refused hello.
#[must_use]
pub fn refusal(refusal: Refusal) -> wire::ServerEnvelope {
    let (kind, limit) = match refusal {
        Refusal::NotAllowed => (wire::RefusalKind::NotAllowed, ""),
        Refusal::UnknownProfile => (wire::RefusalKind::UnknownProfile, ""),
        Refusal::Gone => (wire::RefusalKind::Gone, ""),
        Refusal::SpeakerPresent => (wire::RefusalKind::SpeakerPresent, ""),
        Refusal::OverLimit { limit } => (wire::RefusalKind::OverLimit, limit),
        Refusal::NoId => (wire::RefusalKind::NoId, ""),
        Refusal::JournalFailed => (wire::RefusalKind::JournalFailed, ""),
        Refusal::Draining { .. } => (wire::RefusalKind::Draining, ""),
        _ => (wire::RefusalKind::Unspecified, ""),
    };
    let retry_after_ms = if let Refusal::Draining { retry_after_ms } = refusal {
        retry_after_ms
    } else {
        0
    };
    let refused = wire::Refusal {
        kind: kind.into(),
        limit: limit.to_owned(),
        retry_after_ms,
    };
    wire::ServerEnvelope {
        message: Some(Message::Refusal(refused)),
    }
}

/// A role.
const fn role_of(role: Role) -> wire::Role {
    match role {
        Role::Speaker => wire::Role::Speaker,
        Role::Editor => wire::Role::Editor,
        Role::Viewer => wire::Role::Viewer,
        _ => wire::Role::Unspecified,
    }
}

/// Why a session ended.
const fn close_reason(reason: CloseReason) -> wire::CloseReason {
    match reason {
        CloseReason::Left => wire::CloseReason::Left,
        CloseReason::TooSlow => wire::CloseReason::TooSlow,
        CloseReason::Replaced => wire::CloseReason::Replaced,
        CloseReason::Revoked => wire::CloseReason::Revoked,
        CloseReason::Expired => wire::CloseReason::Expired,
        CloseReason::JournalFailed => wire::CloseReason::JournalFailed,
        CloseReason::Draining => wire::CloseReason::Draining,
        _ => wire::CloseReason::Unspecified,
    }
}

/// The core's answer to a command.
fn answer_of(ask: u64, answer: Answer) -> wire::CommandAnswer {
    use wire::command_answer::Kind;
    let kind = match answer {
        Answer::Taken => Kind::Taken(wire::Taken {}),
        Answer::AlreadyHad => Kind::AlreadyHad(wire::AlreadyHad {}),
        Answer::Ignored(why) => {
            let why = match why {
                shruti_core::Ignored::UnknownWish => wire::IgnoredKind::UnknownWish,
                shruti_core::Ignored::LateAnswer => wire::IgnoredKind::LateAnswer,
                shruti_core::Ignored::WrongKind => wire::IgnoredKind::WrongKind,
                shruti_core::Ignored::PlacementOff => wire::IgnoredKind::PlacementOff,
            };
            Kind::Ignored(wire::Ignored { kind: why.into() })
        }
        Answer::Refused(why) => Kind::Refused(refused_of(why)),
        Answer::Fault(fault) => Kind::Fault(wire::Fault {
            rule: fault.rule.to_owned(),
        }),
    };
    wire::CommandAnswer {
        ask,
        kind: Some(kind),
    }
}

/// Why a command was refused.
fn refused_of(why: Refused) -> wire::CommandRefused {
    use wire::RefusedKind as Kind;
    let (kind, expected, limit, rule) = match why {
        Refused::Finished => (Kind::Finished, 0, "", ""),
        Refused::Stopping => (Kind::Stopping, 0, "", ""),
        Refused::Paused => (Kind::Paused, 0, "", ""),
        Refused::Gap { expected } => (Kind::Gap, expected.0, "", ""),
        Refused::PastCut => (Kind::PastCut, 0, "", ""),
        Refused::OverLimit { limit } => (Kind::OverLimit, 0, limit, ""),
        Refused::Conflict { rule } => (Kind::Conflict, 0, "", rule),
        Refused::UnknownPart => (Kind::UnknownPart, 0, "", ""),
        Refused::UnknownQuestion => (Kind::UnknownQuestion, 0, "", ""),
        Refused::UnknownLanguage => (Kind::UnknownLanguage, 0, "", ""),
        Refused::UnknownField => (Kind::UnknownField, 0, "", ""),
        Refused::NothingToUndo => (Kind::NothingToUndo, 0, "", ""),
        Refused::BadField => (Kind::BadField, 0, "", ""),
    };
    wire::CommandRefused {
        kind: kind.into(),
        expected,
        limit: limit.to_owned(),
        rule: rule.to_owned(),
    }
}

/// Live words.
fn live_of(live: &LiveWords) -> wire::LiveWords {
    wire::LiveWords {
        part: live.part.0,
        settled: live.settled.as_str().to_owned(),
        moving: live.moving.as_str().to_owned(),
    }
}

/// A note.
const fn note_of(note: Note) -> wire::Note {
    use wire::note::Kind;
    let kind = match note {
        Note::CutByEngine { part, length } => Kind::CutByEngine(wire::CutByEngine {
            part: part.0,
            length: length.0,
        }),
        Note::SendAgainFrom { part, offset } => Kind::SendAgainFrom(wire::SendAgainFrom {
            part: part.0,
            offset: offset.0,
        }),
    };
    wire::Note { kind: Some(kind) }
}

/// A fault of the world met during a step.
fn failure_of(failure: Failure) -> wire::Failure {
    use wire::failure::Kind;
    let kind = match failure {
        Failure::HearingFailed {
            part,
            recogniser,
            why,
        } => Kind::HearingFailed(hearing_failed(part, recogniser, why)),
        Failure::AnswerRefused {
            part,
            recogniser,
            why,
        } => Kind::AnswerRefused(wire::AnswerRefused {
            part: part.0,
            recogniser: u32::from(recogniser.0),
            why: answer_fault(why).into(),
        }),
        Failure::HearingTimedOut { part, recogniser } => {
            Kind::HearingTimedOut(wire::HearingTimedOut {
                part: part.0,
                recogniser: u32::from(recogniser.0),
            })
        }
        Failure::LiveFailed { part } => Kind::LiveFailed(wire::LiveFailed { part: part.0 }),
        Failure::PlacementRefused { why } => Kind::PlacementRefused(wire::PlacementRefused {
            why: placement_fault(why).into(),
        }),
        Failure::PlacementFailed { wish } => Kind::PlacementFailed(wire::PlacementFailed {
            wish: Some(wire::WishId {
                epoch: wish.epoch.0,
                number: wish.number,
            }),
        }),
        Failure::WordsNotCovered { count } => Kind::WordsNotCovered(wire::WordsNotCovered {
            count: u64::from(count),
        }),
    };
    wire::Failure { kind: Some(kind) }
}

/// A recogniser failed.
fn hearing_failed(
    part: PartNo,
    recogniser: shruti_core::RecogniserNo,
    why: WishFailed,
) -> wire::HearingFailed {
    wire::HearingFailed {
        part: part.0,
        recogniser: u32::from(recogniser.0),
        why: wish_failed(why).into(),
    }
}

/// Why a wish failed.
const fn wish_failed(why: WishFailed) -> wire::WishFailed {
    match why {
        WishFailed::Error => wire::WishFailed::Error,
        WishFailed::Refused => wire::WishFailed::Refused,
        WishFailed::Unavailable => wire::WishFailed::Unavailable,
    }
}

/// Why a recogniser's answer was refused.
const fn answer_fault(why: AnswerFault) -> wire::AnswerFault {
    match why {
        AnswerFault::TooLong => wire::AnswerFault::TooLong,
        AnswerFault::TooManyWords => wire::AnswerFault::TooManyWords,
        AnswerFault::ForeignScript => wire::AnswerFault::ForeignScript,
        AnswerFault::ControlCharacters => wire::AnswerFault::ControlCharacters,
        AnswerFault::BadTimes => wire::AnswerFault::BadTimes,
        AnswerFault::Phantom => wire::AnswerFault::Phantom,
        AnswerFault::Repeats => wire::AnswerFault::Repeats,
    }
}

/// What a client needs to know before it opens a dictation.
#[must_use]
pub fn description(description: &Description) -> wire::Description {
    let profiles = description
        .profiles
        .iter()
        .map(|profile| wire::ProfileDescription {
            name: profile.name.clone(),
            languages: profile.languages.clone(),
            language: profile.language.clone(),
            sample_rate_hz: profile.sample_rate.0,
            part_ms_max: profile.part_ms_max,
            keeps_sound: profile.keeps_sound,
        });
    let cutting = description.cutting;
    wire::Description {
        profiles: profiles.collect(),
        resume_seconds: description.resume_seconds,
        queue_messages_max: description.queue_messages_max,
        cutting: Some(wire::CuttingHints {
            pause_ms: cutting.pause_ms,
            part_ms_min: cutting.part_ms_min,
            part_ms_soft_max: cutting.part_ms_soft_max,
        }),
    }
}

/// A client's envelope that does not fit the protocol: what was wrong, without its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireProblem(pub &'static str);

/// Reads a client's envelope.
///
/// # Errors
///
/// What does not fit.
pub fn client_frame(envelope: wire::ClientEnvelope) -> Result<ClientFrame, WireProblem> {
    use wire::client_envelope::Message as Envelope;
    match envelope.message {
        Some(Envelope::Hello(hello)) => greeting_of(hello).map(ClientFrame::Hello),
        Some(Envelope::Command(message)) => {
            let ask = message.ask;
            let command = message
                .command
                .ok_or(WireProblem("a command without its kind"))?;
            let command = command_of(command)?;
            Ok(ClientFrame::Command(ClientMessage { ask, command }))
        }
        Some(Envelope::Sync(sync)) => Ok(ClientFrame::Sync(sync.ask)),
        None => Err(WireProblem("an empty envelope")),
    }
}

/// Reads a hello with the person it acts for, if any.
fn greeting_of(mut hello: wire::Hello) -> Result<Greeting, WireProblem> {
    let on_behalf_of = hello.on_behalf_of.take();
    let fits = |name: &String| !name.is_empty() && name.chars().count() <= ON_BEHALF_OF_CHARS_MAX;
    if on_behalf_of.as_ref().is_some_and(|name| !fits(name)) {
        return Err(WireProblem("an on_behalf_of of 1 to 256 characters"));
    }
    Ok(Greeting {
        hello: hello_of(hello)?,
        on_behalf_of,
        join: shruti_server::JoinOptions::default(),
    })
}

/// Reads a hello.
fn hello_of(hello: wire::Hello) -> Result<Hello, WireProblem> {
    match hello.kind.ok_or(WireProblem("a hello without its kind"))? {
        wire::hello::Kind::Open(open) => Ok(Hello::Open {
            role: role_from(open.role)?,
            profile: open.profile,
        }),
        wire::hello::Kind::Attach(attach) => Ok(Hello::Attach {
            dictation: DictationId::parse(&attach.dictation_id).ok_or(WireProblem(
                "a dictation id of 1 to 64 letters, digits, - or _",
            ))?,
            role: role_from(attach.role)?,
            received: Seq(attach.received_seq),
        }),
    }
}

/// Reads a role; unspecified is refused.
fn role_from(role: i32) -> Result<Role, WireProblem> {
    match wire::Role::try_from(role) {
        Ok(wire::Role::Speaker) => Ok(Role::Speaker),
        Ok(wire::Role::Editor) => Ok(Role::Editor),
        Ok(wire::Role::Viewer) => Ok(Role::Viewer),
        Ok(wire::Role::Unspecified) | Err(_) => Err(WireProblem("a role")),
    }
}

/// Reads a cut; a cut that does not say whether a voice was heard says it was (the safe side).
fn cut_of(cut: &wire::Cut) -> ClientCommand {
    ClientCommand::Cut {
        part: PartNo(cut.part),
        part_start: SampleOffset(cut.part_start),
        length: Samples(cut.length),
        voiced: cut.voiced.unwrap_or(true),
    }
}

/// Reads a command.
fn command_of(command: wire::client_message::Command) -> Result<ClientCommand, WireProblem> {
    use wire::client_message::Command as Wire;
    Ok(match command {
        Wire::Sound(sound) => ClientCommand::Sound(Frame {
            part: PartNo(sound.part),
            part_start: SampleOffset(sound.part_start),
            offset: Samples(sound.offset),
            pcm: crate::json::samples(&sound.pcm).ok_or(WireProblem("whole 16-bit samples"))?,
        }),
        Wire::Cut(cut) => cut_of(&cut),
        Wire::Discard(discard) => ClientCommand::Discard {
            part: PartNo(discard.part),
        },
        Wire::Pause(_) => ClientCommand::Pause,
        Wire::Unpause(_) => ClientCommand::Unpause,
        Wire::Language(language) => ClientCommand::Language {
            code: language.code,
        },
        Wire::Focus(focus) => ClientCommand::Focus(Focus {
            field: focus.field.map(FieldId),
            row: focus.row,
            only: focus.only,
        }),
        Wire::Undo(undo) => ClientCommand::Undo {
            part: undo.part.map(PartNo),
        },
        Wire::Answer(answer) => ClientCommand::Answer {
            question: QuestionId(answer.question),
            reply: reply_from(answer.reply)?,
        },
        Wire::Edited(edited) => ClientCommand::Edited {
            items: edited.items.into_iter().map(ItemId).collect(),
        },
        Wire::Stop(stop) => ClientCommand::Stop {
            next_part: PartNo(stop.next_part),
        },
    })
}

/// Reads the person's reply.
fn reply_from(reply: Option<wire::Reply>) -> Result<Reply, WireProblem> {
    let kind = reply.and_then(|reply| reply.kind);
    match kind.ok_or(WireProblem("a reply"))? {
        wire::reply::Kind::Choose(option) => Ok(Reply::Choose(option)),
        wire::reply::Kind::Typed(text) => Ok(Reply::Typed(Spoken::new(text))),
        wire::reply::Kind::Dismiss(_) => Ok(Reply::Dismiss),
    }
}
