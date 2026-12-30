//! The JSON form of the protocol (`docs/protocol.md`), used by WebSocket and by server-sent events
//! with HTTP. Events, answers, live words, notes, failures and the board have the shapes of
//! `shruti-json`, which the WebAssembly package shares. Sound in JSON is `pcm16le`: base64 of
//! little-endian 16-bit samples; WebSocket and HTTP may carry it as a binary message instead.
//! Text is private: nothing here logs.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use shruti_core::{Command, Frame, PartNo, SampleOffset, Samples, Seq};
use shruti_json::reader::{JsonProblem, Object};
use shruti_json::{
    answer_json, board_json, event_json, failure_json, live_words_json, note_json, read_command,
    readiness_json,
};
use shruti_server::{
    ClientCommand, ClientMessage, CloseReason, Description, DictationId, Hello, Refusal, Role,
    ServerMessage,
};

/// One message from a client.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClientFrame {
    /// The first message: open or attach.
    Hello(Greeting),
    /// A command.
    Command(ClientMessage),
    /// Asks for `synced` once everything before it was sent.
    Sync(u64),
}

/// A hello, and the person the caller acts for when it says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Greeting {
    /// Open or attach.
    pub hello: Hello,
    /// The person a service acts for (`onBehalfOf`); the hook must allow it to delegate.
    pub on_behalf_of: Option<String>,
    /// Whether it asks to take over the speaker (`takeOver`), the lease it resumes (`lease`), and
    /// whether it hands over when taken over (`handsOver`).
    pub join: shruti_server::JoinOptions,
}

impl Greeting {
    /// The caller the transport named, acting for the person this hello names.
    #[must_use]
    pub fn caller(&self, caller: shruti_server::Caller) -> shruti_server::Caller {
        // A hello without `onBehalfOf` keeps the person the transport's identify named (the
        // host's hooks may name one); a hello that names one acts for that person.
        match self.on_behalf_of.as_deref() {
            Some(person) => caller.acting_for(Some(person)),
            None => caller,
        }
    }
}

/// The most characters of an `onBehalfOf` name.
pub const ON_BEHALF_OF_CHARS_MAX: usize = 256;

/// Bytes before the samples in a binary sound message: ask, part, part start, offset.
pub const SOUND_HEADER_BYTES: usize = 28;

/// Reads a client's text message.
///
/// # Errors
///
/// Where the JSON does not fit the protocol.
pub fn read_client_frame(text: &str) -> Result<ClientFrame, JsonProblem> {
    read_client_frame_marked(text).map(|(frame, _mark)| frame)
}

/// Reads a client's text message, with the marks a `cut` carries (`label`, `saidAtMs`,
/// `rehomedFrom`).
///
/// # Errors
///
/// Where the JSON does not fit the protocol.
pub fn read_client_frame_marked(
    text: &str,
) -> Result<(ClientFrame, Option<crate::marks::PartMark>), JsonProblem> {
    let mut value = shruti_json::parse(text, "message")?;
    let mark = match value.get_mut("command").and_then(Value::as_object_mut) {
        Some(command) => crate::marks::take(command).map_err(|(key, problem)| {
            JsonProblem::new(&format!("message.command.{key}"), problem)
        })?,
        None => None,
    };
    read_client_value(&value).map(|frame| (frame, mark))
}

/// Reads a client's message, parsed.
fn read_client_value(value: &Value) -> Result<ClientFrame, JsonProblem> {
    match Object::kind_of(value, "message")? {
        "open" | "attach" => read_hello(value).map(ClientFrame::Hello),
        "command" => {
            let object = Object::open(value, "message", &["kind", "ask", "command"])?;
            let ask = object.whole("ask")?;
            let command = read_client_command(object.required("command")?, "message.command")?;
            Ok(ClientFrame::Command(ClientMessage { ask, command }))
        }
        "sync" => {
            let object = Object::open(value, "message", &["kind", "ask"])?;
            object.whole("ask").map(ClientFrame::Sync)
        }
        _ => Err(JsonProblem::new(
            "message.kind",
            "expected one of open, attach, command, sync",
        )),
    }
}

/// Reads a hello with the person it acts for, if any.
fn read_hello(value: &Value) -> Result<Greeting, JsonProblem> {
    let known = [
        "kind",
        "profile",
        "dictationId",
        "role",
        "receivedSeq",
        "onBehalfOf",
        "takeOver",
        "lease",
        "handsOver",
        "traceparent",
    ];
    let object = Object::open(value, "message", &known)?;
    let on_behalf_of = object.optional_string("onBehalfOf")?;
    let fits = |name: &String| !name.is_empty() && name.chars().count() <= ON_BEHALF_OF_CHARS_MAX;
    if on_behalf_of.as_ref().is_some_and(|name| !fits(name)) {
        let problem = "expected 1 to 256 characters";
        return Err(JsonProblem::new(&object.path_of("onBehalfOf"), problem));
    }
    let hello = hello_of(value)?;
    let mut join = shruti_server::JoinOptions::default();
    join.take_over = object.bool_or("takeOver", false)?;
    join.hands_over = object.bool_or("handsOver", false)?;
    join.lease = object.optional_string("lease")?;
    if join
        .lease
        .as_ref()
        .is_some_and(|lease| lease.is_empty() || lease.chars().count() > 128)
    {
        return Err(JsonProblem::new(
            &object.path_of("lease"),
            "expected 1 to 128 characters",
        ));
    }
    Ok(Greeting {
        hello,
        on_behalf_of,
        join,
    })
}

/// Reads a hello: `{ kind: "open", profile, role }` or
/// `{ kind: "attach", dictationId, role, receivedSeq }`, each with an optional `onBehalfOf`, and
/// an optional `traceparent` read apart ([`crate::nadi::trace::of_hello`]).
fn hello_of(value: &Value) -> Result<Hello, JsonProblem> {
    if Object::kind_of(value, "message")? == "open" {
        let known = [
            "kind",
            "profile",
            "role",
            "onBehalfOf",
            "takeOver",
            "lease",
            "handsOver",
            "traceparent",
        ];
        let object = Object::open(value, "message", &known)?;
        return Ok(Hello::Open {
            profile: object.string("profile")?,
            role: read_role(&object)?,
        });
    }
    let known = [
        "kind",
        "dictationId",
        "role",
        "receivedSeq",
        "onBehalfOf",
        "takeOver",
        "lease",
        "handsOver",
        "traceparent",
    ];
    let object = Object::open(value, "message", &known)?;
    let id = object.string("dictationId")?;
    let dictation = DictationId::parse(&id).ok_or_else(|| {
        let problem = "expected 1 to 64 letters, digits, - or _";
        JsonProblem::new(&object.path_of("dictationId"), problem)
    })?;
    Ok(Hello::Attach {
        dictation,
        role: read_role(&object)?,
        received: Seq(object.whole_or("receivedSeq", 0)?),
    })
}

/// Reads `"speaker"`, `"editor"` or `"viewer"`.
fn read_role(object: &Object<'_>) -> Result<Role, JsonProblem> {
    match object.string("role")?.as_str() {
        "speaker" => Ok(Role::Speaker),
        "editor" => Ok(Role::Editor),
        "viewer" => Ok(Role::Viewer),
        _ => Err(JsonProblem::new(
            &object.path_of("role"),
            "expected speaker, editor or viewer",
        )),
    }
}

/// Reads a command a client may send: every command of the core but `tick` and `result`, and
/// sound as `pcm16le`.
fn read_client_command(value: &Value, path: &str) -> Result<ClientCommand, JsonProblem> {
    if Object::kind_of(value, path)? == "sound" {
        return read_sound(value, path).map(ClientCommand::Sound);
    }
    Ok(match read_command(value, path)? {
        Command::Cut {
            part,
            part_start,
            length,
            voiced,
        } => ClientCommand::Cut {
            part,
            part_start,
            length,
            voiced,
        },
        Command::Discard { part } => ClientCommand::Discard { part },
        Command::Pause => ClientCommand::Pause,
        Command::Unpause => ClientCommand::Unpause,
        Command::Language { code } => ClientCommand::Language { code },
        Command::Focus(focus) => ClientCommand::Focus(focus),
        Command::Undo { part } => ClientCommand::Undo { part },
        Command::Answer { question, reply } => ClientCommand::Answer { question, reply },
        Command::Edited { items } => ClientCommand::Edited { items },
        Command::Stop { next_part } => ClientCommand::Stop { next_part },
        Command::Sound(_)
        | Command::Tick
        | Command::Result { .. }
        | Command::LateText { .. }
        | Command::Reserve { .. } => return Err(not_for_clients(path)),
        Command::PlaceAgain | Command::AddField { .. } => {
            let problem =
                "placeAgain and addField are taken by the core and shruti-wasm, not by the hub yet";
            return Err(JsonProblem::new(&format!("{path}.kind"), problem));
        }
    })
}

/// A command only the hub gives itself.
fn not_for_clients(path: &str) -> JsonProblem {
    let problem = "the hub sends ticks and results itself; late text is not taken from clients yet";
    JsonProblem::new(path, problem)
}

/// Reads `{ kind: "sound", part, partStart, offset, pcm16le }`.
fn read_sound(value: &Value, path: &str) -> Result<Frame, JsonProblem> {
    let known = ["kind", "part", "partStart", "offset", "pcm16le"];
    let object = Object::open(value, path, &known)?;
    let encoded = object.string("pcm16le")?;
    let bytes = STANDARD.decode(encoded.as_bytes()).map_err(|_bad| {
        JsonProblem::new(
            &object.path_of("pcm16le"),
            "expected base64 (standard alphabet)",
        )
    })?;
    let pcm = samples(&bytes).ok_or_else(|| {
        JsonProblem::new(&object.path_of("pcm16le"), "expected whole 16-bit samples")
    })?;
    Ok(Frame {
        part: PartNo(object.whole("part")?),
        part_start: SampleOffset(object.whole("partStart")?),
        offset: Samples(object.whole("offset")?),
        pcm,
    })
}

/// Reads a binary sound message: `ask` (8 bytes), `part` (4), `partStart` (8), `offset` (8),
/// then the samples, all little-endian.
///
/// # Errors
///
/// A message shorter than its header, or with half a sample.
pub fn read_binary_sound(bytes: &[u8]) -> Result<ClientMessage, JsonProblem> {
    let short = || JsonProblem::new("sound", "expected 28 bytes of header, then whole samples");
    let (header, rest) = bytes
        .split_at_checked(SOUND_HEADER_BYTES)
        .ok_or_else(short)?;
    let (ask, header) = header.split_first_chunk::<8>().ok_or_else(short)?;
    let (part, header) = header.split_first_chunk::<4>().ok_or_else(short)?;
    let (part_start, header) = header.split_first_chunk::<8>().ok_or_else(short)?;
    let (offset, _none) = header.split_first_chunk::<8>().ok_or_else(short)?;
    let frame = Frame {
        part: PartNo(u32::from_le_bytes(*part)),
        part_start: SampleOffset(u64::from_le_bytes(*part_start)),
        offset: Samples(u64::from_le_bytes(*offset)),
        pcm: samples(rest).ok_or_else(short)?,
    };
    Ok(ClientMessage {
        ask: u64::from_le_bytes(*ask),
        command: ClientCommand::Sound(frame),
    })
}

/// Little-endian 16-bit samples; `None` for half a sample.
pub(crate) fn samples(bytes: &[u8]) -> Option<Vec<i16>> {
    if bytes.len() & 1 == 1 {
        return None;
    }
    bytes
        .chunks(2)
        .map(|pair| <[u8; 2]>::try_from(pair).ok().map(i16::from_le_bytes))
        .collect()
}

/// Samples as `pcm16le` base64, the way a client writes them.
#[must_use]
pub fn pcm16le(pcm: &[i16]) -> String {
    let bytes: Vec<u8> = pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    STANDARD.encode(bytes)
}

/// A welcome as JSON; `lease`, `nextPart` and `nextPartStart` only for a speaker of a 1.1 hub.
fn welcome_json(
    (dictation, role, latest): (&DictationId, Role, Seq),
    lease: Option<&str>,
    next: Option<(PartNo, SampleOffset)>,
) -> Value {
    let mut welcome = json!({
        "kind": "welcome", "dictationId": dictation.as_str(), "role": role.name(),
        "latestSeq": latest.0,
    });
    if let Some(object) = welcome.as_object_mut() {
        if let Some(lease) = lease {
            let _old = object.insert("lease".to_owned(), Value::from(lease));
        }
        if let Some((part, start)) = next {
            let _part = object.insert("nextPart".to_owned(), Value::from(part.0));
            let _start = object.insert("nextPartStart".to_owned(), Value::from(start.0));
        }
    }
    welcome
}

/// A message of the hub.
#[must_use]
pub fn server_json(message: &ServerMessage) -> Value {
    match message {
        ServerMessage::Welcome {
            dictation,
            role,
            latest,
            lease,
            next,
        } => welcome_json((dictation, *role, *latest), lease.as_deref(), *next),
        ServerMessage::Event(event) => json!({ "kind": "event", "event": event_json(event) }),
        ServerMessage::Snapshot {
            board,
            focus,
            latest,
        } => {
            json!({ "kind": "snapshot", "board": board_json(board, focus), "latestSeq": latest.0 })
        }
        ServerMessage::Answer { ask, answer } => answer_message_json(*ask, answer),
        ServerMessage::NotAllowed { ask } => json!({ "kind": "notAllowed", "ask": ask }),
        ServerMessage::Live(live) => json!({ "kind": "live", "live": live_words_json(live) }),
        ServerMessage::Note(note) => json!({ "kind": "note", "note": note_json(note) }),
        ServerMessage::Failure(failure) => {
            json!({ "kind": "failure", "failure": failure_json(failure) })
        }
        ServerMessage::Readiness(readiness) => {
            json!({ "kind": "readiness", "readiness": readiness_json(readiness) })
        }
        ServerMessage::ClosedFor { reason, detail } => {
            json!({ "kind": "closed", "reason": close_reason_name(*reason), "detail": detail })
        }
        ServerMessage::Closed(reason) => {
            json!({ "kind": "closed", "reason": close_reason_name(*reason) })
        }
        ServerMessage::GoAway { retry_after_ms } => {
            json!({ "kind": "goAway", "retryAfterMs": retry_after_ms })
        }
        ServerMessage::HandingOver { wait_ms } => handing_over_json(*wait_ms),
        ServerMessage::Speakers(speakers) => crate::speakers::wire::speakers_json(speakers),
        // A message added to shruti-server after this crate; clients ignore unknown kinds.
        _ => json!({ "kind": "unknown" }),
    }
}

/// `{ kind: "answer", ask, answer }`.
fn answer_message_json(ask: u64, answer: &shruti_core::Answer) -> Value {
    json!({ "kind": "answer", "ask": ask, "answer": answer_json(answer) })
}

/// `{ kind: "handingOver", waitMs }`.
fn handing_over_json(wait_ms: u64) -> Value {
    json!({ "kind": "handingOver", "waitMs": wait_ms })
}

/// The name of a close reason.
#[must_use]
pub const fn close_reason_name(reason: CloseReason) -> &'static str {
    match reason {
        CloseReason::Left => "left",
        CloseReason::TooSlow => "tooSlow",
        CloseReason::Replaced => "replaced",
        CloseReason::Revoked => "revoked",
        CloseReason::Expired => "expired",
        CloseReason::JournalFailed => "journalFailed",
        CloseReason::Draining => "draining",
        _ => "unknown",
    }
}

/// `{ kind: "refusal", refusal: { kind, limit? } }`.
#[must_use]
pub fn refusal_json(refusal: Refusal) -> Value {
    let inner = match refusal {
        Refusal::NotAllowed => json!({ "kind": "notAllowed" }),
        Refusal::UnknownProfile => json!({ "kind": "unknownProfile" }),
        Refusal::Gone => json!({ "kind": "gone" }),
        Refusal::SpeakerPresent => json!({ "kind": "speakerPresent" }),
        Refusal::OverLimit { limit } => json!({ "kind": "overLimit", "limit": limit }),
        Refusal::NoId => json!({ "kind": "noId" }),
        Refusal::JournalFailed => json!({ "kind": "journalFailed" }),
        Refusal::Draining { retry_after_ms } => {
            json!({ "kind": "draining", "retryAfterMs": retry_after_ms })
        }
        _ => json!({ "kind": "unknown" }),
    };
    json!({ "kind": "refusal", "refusal": inner })
}

/// `{ kind: "synced", ask }`.
#[must_use]
pub fn synced_json(ask: u64) -> Value {
    json!({ "kind": "synced", "ask": ask })
}

/// `{ kind: "problem", path, problem }`: a client's message that does not fit the protocol.
#[must_use]
pub fn problem_json(problem: &JsonProblem) -> Value {
    json!({ "kind": "problem", "path": problem.path, "problem": problem.problem })
}

/// What a client needs to know before it opens a dictation.
#[must_use]
pub fn description_json(description: &Description) -> Value {
    let profiles = description.profiles.iter().map(|profile| {
        json!({
            "name": profile.name, "languages": profile.languages, "language": profile.language,
            "sampleRateHz": profile.sample_rate.0, "partMsMax": profile.part_ms_max,
            "keepsSound": profile.keeps_sound,
        })
    });
    let cutting = &description.cutting;
    json!({
        "profiles": profiles.collect::<Vec<Value>>(),
        "resumeSeconds": description.resume_seconds,
        "queueMessagesMax": description.queue_messages_max,
        "cutting": {
            "pauseMs": cutting.pause_ms, "partMsMin": cutting.part_ms_min,
            "partMsSoftMax": cutting.part_ms_soft_max,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-001
    #[test]
    fn a_binary_sound_message_means_the_same_as_its_json() {
        let pcm = [1_i16, -2, 300];
        let text = format!(
            r#"{{ "kind": "command", "ask": 5, "command": {{ "kind": "sound", "part": 2,
            "partStart": 32000, "offset": 160, "pcm16le": "{}" }} }}"#,
            pcm16le(&pcm)
        );
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&5_u64.to_le_bytes());
        bytes.extend_from_slice(&2_u32.to_le_bytes());
        bytes.extend_from_slice(&32_000_u64.to_le_bytes());
        bytes.extend_from_slice(&160_u64.to_le_bytes());
        for sample in pcm {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let from_json = read_client_frame(&text).unwrap();
        let from_binary = read_binary_sound(&bytes).unwrap();
        assert_eq!(from_json, ClientFrame::Command(from_binary));
        assert!(read_binary_sound(&bytes[..bytes.len() - 1]).is_err());
        assert!(read_binary_sound(&bytes[..10]).is_err());
    }

    // covers: REQ-SERVE-001
    #[test]
    fn hellos_are_read() {
        let open = r#"{ "kind": "open", "profile": "notes", "role": "speaker" }"#;
        let expected = Hello::Open {
            profile: "notes".to_owned(),
            role: Role::Speaker,
        };
        let greeting = Greeting {
            hello: expected,
            on_behalf_of: None,
            join: shruti_server::JoinOptions::default(),
        };
        assert_eq!(
            read_client_frame(open).unwrap(),
            ClientFrame::Hello(greeting)
        );
        let delegated = r#"{ "kind": "open", "profile": "notes", "role": "speaker",
            "onBehalfOf": "a person" }"#;
        let ClientFrame::Hello(delegated) = read_client_frame(delegated).unwrap() else {
            panic!("a hello");
        };
        assert_eq!(delegated.on_behalf_of.as_deref(), Some("a person"));
        let empty =
            r#"{ "kind": "open", "profile": "notes", "role": "speaker", "onBehalfOf": "" }"#;
        assert!(read_client_frame(empty).is_err());
        let attach = r#"{ "kind": "attach", "dictationId": "d-1", "role": "viewer",
            "receivedSeq": 4 }"#;
        assert!(matches!(
            read_client_frame(attach).unwrap(),
            ClientFrame::Hello(Greeting {
                hello: Hello::Attach {
                    received: Seq(4),
                    role: Role::Viewer,
                    ..
                },
                ..
            })
        ));
        let path = r#"{ "kind": "attach", "dictationId": "../x", "role": "viewer" }"#;
        assert!(read_client_frame(path).is_err());
    }

    // covers: REQ-SERVE-061
    #[test]
    fn a_speaker_says_it_hands_over_and_is_told_to() {
        let hello = r#"{ "kind": "attach", "dictationId": "d-1", "role": "speaker",
            "takeOver": true, "handsOver": true }"#;
        let ClientFrame::Hello(greeting) = read_client_frame(hello).unwrap() else {
            panic!("a hello");
        };
        assert!(greeting.join.hands_over && greeting.join.take_over);
        let open = r#"{ "kind": "open", "profile": "notes", "role": "speaker",
            "handsOver": true }"#;
        let ClientFrame::Hello(greeting) = read_client_frame(open).unwrap() else {
            panic!("a hello");
        };
        assert!(greeting.join.hands_over);
        let plain = r#"{ "kind": "open", "profile": "notes", "role": "speaker" }"#;
        let ClientFrame::Hello(greeting) = read_client_frame(plain).unwrap() else {
            panic!("a hello");
        };
        assert!(!greeting.join.hands_over, "off unless said");
        let bad = r#"{ "kind": "open", "profile": "notes", "role": "speaker",
            "handsOver": 1 }"#;
        assert!(read_client_frame(bad).is_err());
        let told = server_json(&ServerMessage::HandingOver { wait_ms: 1_500 });
        assert_eq!(told, json!({ "kind": "handingOver", "waitMs": 1_500 }));
    }

    // covers: REQ-SERVE-001
    #[test]
    fn commands_and_syncs_are_read_and_ticks_refused() {
        let cut = r#"{ "kind": "command", "ask": 1, "command": { "kind": "cut", "part": 0,
            "partStart": 0, "length": 16000 } }"#;
        assert!(matches!(
            read_client_frame(cut).unwrap(),
            ClientFrame::Command(_)
        ));
        let sync = r#"{ "kind": "sync", "ask": 3 }"#;
        assert_eq!(read_client_frame(sync).unwrap(), ClientFrame::Sync(3));
        let tick = r#"{ "kind": "command", "ask": 1, "command": { "kind": "tick" } }"#;
        assert!(read_client_frame(tick).is_err());
    }
}
