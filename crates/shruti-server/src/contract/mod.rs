//! The contract suite of a transport: every transport (gRPC, WebSocket, server-sent events with
//! HTTP, plain HTTP/1 and HTTP/2) runs it against a hub of test doubles, so none can behave
//! differently from the others or from the hub itself ([`InProcess`]).
//!
//! A transport implements [`Transport`]: serve a hub, connect a client as a caller with its first
//! message, and give a [`Connection`] that sends client messages and receives server messages.
//!
//! ```
//! use shruti_server::contract::{InProcess, check};
//! assert_eq!(check(&mut InProcess::default()), Ok(()));
//! ```

pub mod fixture;

use shruti_core::{Answer, Event, EventKind, Seq};

use crate::hub::Hub;
use crate::message::{ClientMessage, CloseReason, Hello, Refusal, ServerMessage};
use crate::role::{Caller, Role};
use crate::session::Session;
use fixture::{Fixture, PROFILE, RESUME_SECONDS, cut, focus_on_notes, frame, hub_settings};

/// One client's connection through a transport. Dropping it disconnects the client.
pub trait Connection {
    /// Sends one message. Its answer comes back through [`Connection::receive`].
    fn send(&mut self, message: ClientMessage);

    /// Every message the hub has queued for this client so far, in order. A transport over a
    /// network waits until they have all arrived.
    fn receive(&mut self) -> Vec<ServerMessage>;
}

/// A transport under test.
pub trait Transport {
    /// Serves this hub from now on; each check calls it with a new hub.
    fn serve(&mut self, hub: &Hub);

    /// Connects a client as this caller, with its first message.
    ///
    /// # Errors
    ///
    /// The hub's refusal, as the client receives it.
    fn connect(&mut self, caller: &Caller, hello: &Hello) -> Result<Box<dyn Connection>, Refusal>;
}

/// One broken clause of the contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractBreak {
    /// The check that found it.
    pub check: &'static str,
    /// What happened, without text or sound.
    pub detail: String,
}

/// Runs every check, each on a new hub; returns every break found.
///
/// # Errors
///
/// The breaks.
pub fn check(transport: &mut dyn Transport) -> Result<(), Vec<ContractBreak>> {
    let checks: [(&'static str, Check); 8] = [
        ("every client sees the same events in order", same_events),
        ("a role sends only what it may", roles),
        ("a client resumes after the events it has", resume),
        ("a client ahead of the hub gets a snapshot", snapshot),
        ("an unknown dictation is gone", gone),
        ("the host's hook decides", hook),
        ("one speaker at a time", one_speaker),
        ("a dictation with no client expires", expiry),
    ];
    let breaks: Vec<ContractBreak> = checks
        .iter()
        .filter_map(|(name, run)| {
            run(transport).err().map(|detail| ContractBreak {
                check: name,
                detail,
            })
        })
        .collect();
    if breaks.is_empty() {
        Ok(())
    } else {
        Err(breaks)
    }
}

/// One check; the error says what was wrong.
type Check = fn(&mut dyn Transport) -> Result<(), String>;

/// The hub itself as a transport: a connection is a session.
#[derive(Default)]
pub struct InProcess {
    hub: Option<Hub>,
}

/// A session as a connection.
struct InProcessConnection {
    session: Session,
}

impl Transport for InProcess {
    fn serve(&mut self, hub: &Hub) {
        self.hub = Some(hub.clone());
    }

    fn connect(&mut self, caller: &Caller, hello: &Hello) -> Result<Box<dyn Connection>, Refusal> {
        let hub = self.hub.as_ref().ok_or(Refusal::Gone)?;
        let session = hub.connect(caller, hello)?;
        Ok(Box::new(InProcessConnection { session }))
    }
}

impl Connection for InProcessConnection {
    fn send(&mut self, message: ClientMessage) {
        // The answer, or why there is none, is also in the session's queue.
        let _in_the_queue = self.session.send(message);
    }

    fn receive(&mut self) -> Vec<ServerMessage> {
        self.session.pull_all()
    }
}

/// A new fixture served by the transport, with the usual rights.
fn serve(transport: &mut dyn Transport) -> Result<Fixture, String> {
    let fixture = Fixture::new(hub_settings()).map_err(|problems| format!("{problems:?}"))?;
    for role in [Role::Speaker, Role::Editor, Role::Viewer] {
        fixture.access.allow(role.name(), role);
    }
    transport.serve(&fixture.hub);
    Ok(fixture)
}

/// Connects as the caller named after the role.
fn connect(transport: &mut dyn Transport, hello: &Hello) -> Result<Box<dyn Connection>, String> {
    let role = match hello {
        Hello::Open { role, .. } | Hello::Attach { role, .. } => *role,
    };
    transport
        .connect(&Caller::new(role.name()), hello)
        .map_err(|refusal| format!("connect refused: {refusal:?}"))
}

/// Opens a dictation as its speaker; the connection and the dictation's id.
fn open(transport: &mut dyn Transport) -> Result<(Box<dyn Connection>, Hello), String> {
    let hello = Hello::Open {
        profile: PROFILE.to_owned(),
        role: Role::Speaker,
    };
    let mut speaker = connect(transport, &hello)?;
    let first = speaker.receive();
    let Some(ServerMessage::Welcome { dictation, .. }) = first.first() else {
        return Err("the first message is not a welcome".to_owned());
    };
    let attach = |role| Hello::Attach {
        dictation: dictation.clone(),
        role,
        received: Seq(0),
    };
    Ok((speaker, attach(Role::Editor)))
}

/// A hello to attach to the same dictation with another role, after `received`.
fn attach_as(hello: &Hello, role: Role, received: Seq) -> Hello {
    match hello {
        Hello::Attach { dictation, .. } => Hello::Attach {
            dictation: dictation.clone(),
            role,
            received,
        },
        Hello::Open { .. } => hello.clone(),
    }
}

/// Sends a part's sound and cut.
fn say(connection: &mut dyn Connection, part: u32) {
    let ask = u64::from(part).saturating_mul(2);
    connection.send(ClientMessage {
        ask: ask.saturating_add(1),
        command: frame(part),
    });
    connection.send(ClientMessage {
        ask: ask.saturating_add(2),
        command: cut(part),
    });
}

/// The events among messages.
fn events(messages: &[ServerMessage]) -> Vec<Event> {
    messages
        .iter()
        .filter_map(|message| {
            if let ServerMessage::Event(event) = message {
                Some(event.clone())
            } else {
                None
            }
        })
        .collect()
}

/// Numbers of events, checked to follow each other from `after`.
fn numbers_after(after: u64, events: &[Event]) -> Result<Vec<u64>, String> {
    let numbers: Vec<u64> = events.iter().map(|event| event.seq.0).collect();
    let expected: Vec<u64> = (1..=numbers.len())
        .map(|index| after.saturating_add(u64::try_from(index).unwrap_or(u64::MAX)))
        .collect();
    if numbers == expected {
        Ok(numbers)
    } else {
        Err(format!("events {numbers:?}, expected {expected:?}"))
    }
}

/// A speaker and an editor see the same events, in order; each gets its own answers.
fn same_events(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let (mut speaker, editor_hello) = open(transport)?;
    let mut editor = connect(transport, &editor_hello)?;
    let _welcome = editor.receive();
    say(speaker.as_mut(), 0);
    editor.send(ClientMessage {
        ask: 7,
        command: focus_on_notes(),
    });
    let (heard, seen) = (speaker.receive(), editor.receive());
    let (spoken, edited) = (events(&heard), events(&seen));
    if spoken != edited {
        return Err("the speaker and the editor saw different events".to_owned());
    }
    let _numbers = numbers_after(1, &spoken)?;
    if !spoken
        .iter()
        .any(|event| matches!(event.kind, EventKind::Phrase(_)))
    {
        return Err("no phrase was heard".to_owned());
    }
    let taken = |ask| ServerMessage::Answer {
        ask,
        answer: Answer::Taken,
    };
    let answers_right = heard.contains(&taken(1)) && heard.contains(&taken(2));
    if !answers_right || !seen.contains(&taken(7)) || seen.contains(&taken(1)) {
        return Err("answers did not go to their senders only".to_owned());
    }
    Ok(())
}

/// A viewer's frame and an editor's cut are not allowed and change nothing.
fn roles(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let (mut speaker, editor_hello) = open(transport)?;
    let mut viewer = connect(transport, &attach_as(&editor_hello, Role::Viewer, Seq(1)))?;
    let mut editor = connect(transport, &editor_hello)?;
    let _welcomes = (viewer.receive(), editor.receive());
    viewer.send(ClientMessage {
        ask: 1,
        command: frame(0),
    });
    editor.send(ClientMessage {
        ask: 2,
        command: cut(0),
    });
    let refused_viewer = viewer
        .receive()
        .contains(&ServerMessage::NotAllowed { ask: 1 });
    let refused_editor = editor
        .receive()
        .contains(&ServerMessage::NotAllowed { ask: 2 });
    if !refused_viewer || !refused_editor {
        return Err("a message outside the role was not refused".to_owned());
    }
    if !events(&speaker.receive()).is_empty() {
        return Err("a refused message made an event".to_owned());
    }
    Ok(())
}

/// A client that attaches after event 2 gets exactly the events after it.
fn resume(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let (mut speaker, editor_hello) = open(transport)?;
    say(speaker.as_mut(), 0);
    say(speaker.as_mut(), 1);
    let all = events(&speaker.receive());
    let latest = all.last().map_or(1, |event| event.seq.0);
    let mut viewer = connect(transport, &attach_as(&editor_hello, Role::Viewer, Seq(2)))?;
    let messages = viewer.receive();
    let welcomed = matches!(
        messages.first(),
        Some(ServerMessage::Welcome { role: Role::Viewer, latest: Seq(number), .. })
            if *number == latest
    );
    if !welcomed {
        return Err("the first message is not the welcome with the latest event".to_owned());
    }
    let numbers = numbers_after(2, &events(&messages))?;
    if numbers.last().copied().unwrap_or(2) != latest {
        return Err("the resumed client did not get every event after the one it had".to_owned());
    }
    Ok(())
}

/// A client that claims events the hub never had gets a snapshot, never a silent gap.
fn snapshot(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let (_speaker, editor_hello) = open(transport)?;
    let mut viewer = connect(transport, &attach_as(&editor_hello, Role::Viewer, Seq(99)))?;
    let messages = viewer.receive();
    let snapshot = messages
        .iter()
        .any(|message| matches!(message, ServerMessage::Snapshot { latest: Seq(1), .. }));
    if !snapshot || !events(&messages).is_empty() {
        return Err("no snapshot at the latest event".to_owned());
    }
    Ok(())
}

/// An id the hub never gave is gone.
fn gone(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let Some(dictation) = crate::id::DictationId::parse("never-given") else {
        return Err("a plain id did not parse".to_owned());
    };
    let hello = Hello::Attach {
        dictation,
        role: Role::Viewer,
        received: Seq(0),
    };
    match transport.connect(&Caller::new(Role::Viewer.name()), &hello) {
        Err(Refusal::Gone) => Ok(()),
        Err(other) => Err(format!("refused as {other:?}, not gone")),
        Ok(_connection) => Err("attached to a dictation that does not exist".to_owned()),
    }
}

/// A caller without the right is refused; a right withdrawn ends the session.
fn hook(transport: &mut dyn Transport) -> Result<(), String> {
    let fixture = serve(transport)?;
    let (mut speaker, editor_hello) = open(transport)?;
    let stranger = Caller::new("stranger");
    match transport.connect(&stranger, &editor_hello) {
        Err(Refusal::NotAllowed) => {}
        Err(other) => return Err(format!("a stranger was refused as {other:?}")),
        Ok(_connection) => return Err("a stranger attached".to_owned()),
    }
    fixture.access.withdraw(Role::Speaker.name());
    say(speaker.as_mut(), 0);
    let messages = speaker.receive();
    if messages.last() != Some(&ServerMessage::Closed(CloseReason::Revoked)) {
        return Err("a withdrawn right did not end the session".to_owned());
    }
    if !events(&messages).is_empty() {
        return Err("a message after the withdrawal made an event".to_owned());
    }
    Ok(())
}

/// A second speaker is refused while the first is there.
fn one_speaker(transport: &mut dyn Transport) -> Result<(), String> {
    let _fixture = serve(transport)?;
    let (_speaker, editor_hello) = open(transport)?;
    let second = attach_as(&editor_hello, Role::Speaker, Seq(0));
    match transport.connect(&Caller::new(Role::Speaker.name()), &second) {
        Err(Refusal::SpeakerPresent) => Ok(()),
        Err(other) => Err(format!("refused as {other:?}, not as a speaker present")),
        Ok(_connection) => Err("a second speaker attached".to_owned()),
    }
}

/// A dictation whose clients all left is gone once the wait is over.
fn expiry(transport: &mut dyn Transport) -> Result<(), String> {
    let fixture = serve(transport)?;
    let (speaker, editor_hello) = open(transport)?;
    drop(speaker);
    fixture.hub.tick();
    let mut editor = connect(transport, &editor_hello)?;
    drop(editor.receive());
    drop(editor);
    fixture
        .clock
        .advance(shruti_core::DurationMs(RESUME_SECONDS.saturating_mul(1000)));
    fixture.hub.tick();
    match transport.connect(&Caller::new(Role::Editor.name()), &editor_hello) {
        Err(Refusal::Gone) => Ok(()),
        Err(other) => Err(format!("refused as {other:?}, not gone")),
        Ok(_connection) => Err("attached to an expired dictation".to_owned()),
    }
}
