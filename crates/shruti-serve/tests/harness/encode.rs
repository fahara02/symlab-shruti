//! The client's messages on the wire, written the way a client in another language would.

use serde_json::{Value, json};
use shruti_core::Reply;
use shruti_serve::json::pcm16le;
use shruti_serve::proto::v1 as wire;
use shruti_server::{ClientCommand, ClientMessage, Hello, Role};

/// A hello as JSON.
pub fn hello_json(hello: &Hello) -> Value {
    match hello {
        Hello::Open { profile, role } => {
            json!({ "kind": "open", "profile": profile, "role": role.name() })
        }
        Hello::Attach {
            dictation,
            role,
            received,
        } => json!({
            "kind": "attach", "dictationId": dictation.as_str(), "role": role.name(),
            "receivedSeq": received.0,
        }),
        _ => panic!("a hello this harness does not know"),
    }
}

/// A command as JSON; sound as `pcm16le`.
pub fn command_json(message: &ClientMessage) -> Value {
    let command = match &message.command {
        ClientCommand::Sound(frame) => json!({
            "kind": "sound", "part": frame.part.0, "partStart": frame.part_start.0,
            "offset": frame.offset.0, "pcm16le": pcm16le(&frame.pcm),
        }),
        other => shruti_json::command_json(&other.clone().into_command()),
    };
    json!({ "kind": "command", "ask": message.ask, "command": command })
}

/// A sync as JSON.
pub fn sync_json(ask: u64) -> Value {
    json!({ "kind": "sync", "ask": ask })
}

/// A binary sound message, as WebSocket and HTTP carry it.
pub fn sound_bytes(message: &ClientMessage) -> Vec<u8> {
    let ClientCommand::Sound(frame) = &message.command else {
        panic!("not sound");
    };
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&message.ask.to_le_bytes());
    bytes.extend_from_slice(&frame.part.0.to_le_bytes());
    bytes.extend_from_slice(&frame.part_start.0.to_le_bytes());
    bytes.extend_from_slice(&frame.offset.0.to_le_bytes());
    for sample in &frame.pcm {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// A role in the proto.
fn role(role: Role) -> i32 {
    match role {
        Role::Speaker => wire::Role::Speaker,
        Role::Editor => wire::Role::Editor,
        Role::Viewer => wire::Role::Viewer,
        _ => panic!("a role this harness does not know"),
    }
    .into()
}

/// A hello envelope.
pub fn hello_proto(hello: &Hello) -> wire::ClientEnvelope {
    let kind = match hello {
        Hello::Open {
            profile,
            role: as_role,
        } => wire::hello::Kind::Open(wire::Open {
            profile: profile.clone(),
            role: role(*as_role),
        }),
        Hello::Attach {
            dictation,
            role: as_role,
            received,
        } => wire::hello::Kind::Attach(wire::Attach {
            dictation_id: dictation.as_str().to_owned(),
            role: role(*as_role),
            received_seq: received.0,
        }),
        _ => panic!("a hello this harness does not know"),
    };
    let hello = wire::Hello {
        kind: Some(kind),
        on_behalf_of: None,
        hands_over: None,
        traceparent: None,
    };
    wire::ClientEnvelope {
        message: Some(wire::client_envelope::Message::Hello(hello)),
    }
}

/// A sync envelope.
pub fn sync_proto(ask: u64) -> wire::ClientEnvelope {
    wire::ClientEnvelope {
        message: Some(wire::client_envelope::Message::Sync(wire::Sync { ask })),
    }
}

/// A command envelope.
pub fn command_proto(message: &ClientMessage) -> wire::ClientEnvelope {
    use wire::client_message::Command as C;
    let command = match &message.command {
        ClientCommand::Sound(frame) => C::Sound(wire::Sound {
            part: frame.part.0,
            part_start: frame.part_start.0,
            offset: frame.offset.0,
            pcm: frame
                .pcm
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect(),
        }),
        ClientCommand::Cut {
            part,
            part_start,
            length,
            voiced,
        } => C::Cut(wire::Cut {
            part: part.0,
            part_start: part_start.0,
            length: length.0,
            voiced: (!voiced).then_some(false),
        }),
        ClientCommand::Discard { part } => C::Discard(wire::Discard { part: part.0 }),
        ClientCommand::Pause => C::Pause(wire::Pause {}),
        ClientCommand::Unpause => C::Unpause(wire::Unpause {}),
        ClientCommand::Language { code } => C::Language(wire::Language { code: code.clone() }),
        ClientCommand::Focus(focus) => C::Focus(wire::Focus {
            field: focus.field.as_ref().map(|field| field.0.clone()),
            row: focus.row,
            only: focus.only,
        }),
        ClientCommand::Undo { part } => C::Undo(wire::Undo {
            part: part.map(|part| part.0),
        }),
        ClientCommand::Answer { question, reply } => C::Answer(wire::AnswerQuestion {
            question: question.0,
            reply: Some(wire::Reply {
                kind: Some(match reply {
                    Reply::Choose(option) => wire::reply::Kind::Choose(*option),
                    Reply::Typed(text) => wire::reply::Kind::Typed(text.as_str().to_owned()),
                    Reply::Dismiss => wire::reply::Kind::Dismiss(wire::Dismiss {}),
                }),
            }),
        }),
        ClientCommand::Edited { items } => C::Edited(wire::Edited {
            items: items.iter().map(|item| item.0).collect(),
        }),
        ClientCommand::Stop { next_part } => C::Stop(wire::Stop {
            next_part: next_part.0,
        }),
        _ => panic!("a command this harness does not know"),
    };
    let message = wire::ClientMessage {
        ask: message.ask,
        command: Some(command),
    };
    wire::ClientEnvelope {
        message: Some(wire::client_envelope::Message::Command(message)),
    }
}
