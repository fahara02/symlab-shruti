//! A client of any transport as a `Connection` of the contract suite. `send` writes a command
//! and waits until the hub has taken it (a sync after it on the same session), so everything it
//! caused is in every session's queue; `receive` syncs and returns what came. Dropping a client
//! leaves and waits until the server has detached it.

use std::sync::Arc;

use shruti_core::Settings;
use shruti_server::contract::{Connection, Transport};
use shruti_server::{Caller, ClientMessage, Hello, Hub, Refusal, ServerMessage};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::mpsc;

use super::decode::In;
use super::net::{Target, Version, WAIT};
use super::server::{TestServer, start};
use super::{grpc, sse, ws};

/// What a client's reader task gives.
#[derive(Debug)]
pub enum Incoming {
    In(In),
    End,
}

/// The transport-specific half of a client.
pub enum Wire {
    Ws(ws::WsWire),
    Grpc(grpc::GrpcWire),
    Sse(sse::SseWire),
}

impl Wire {
    /// Sends a command; the messages its response holds (HTTP gives the answer there).
    async fn command(&mut self, message: &ClientMessage) -> Vec<ServerMessage> {
        match self {
            Wire::Ws(wire) => wire.command(message).await,
            Wire::Grpc(wire) => wire.command(message).await,
            Wire::Sse(wire) => wire.command(message).await,
        }
    }

    /// Asks for `synced`; false when the session is gone.
    async fn sync(&mut self, ask: u64) -> bool {
        match self {
            Wire::Ws(wire) => wire.sync(ask).await,
            Wire::Grpc(wire) => wire.sync(ask).await,
            Wire::Sse(wire) => wire.sync(ask).await,
        }
    }

    /// Leaves.
    async fn leave(&mut self) {
        match self {
            Wire::Ws(wire) => wire.leave().await,
            Wire::Grpc(wire) => wire.leave(),
            Wire::Sse(wire) => wire.leave().await,
        }
    }
}

/// A connected client.
pub struct Client {
    handle: Handle,
    wire: Wire,
    incoming: mpsc::UnboundedReceiver<Incoming>,
    buffer: Vec<ServerMessage>,
    closed: bool,
    asks: u64,
    leave_on_drop: bool,
}

impl Client {
    /// A client with what arrived before it was handed over.
    pub fn new(
        handle: Handle,
        wire: Wire,
        incoming: mpsc::UnboundedReceiver<Incoming>,
        first: Vec<ServerMessage>,
    ) -> Client {
        Client {
            handle,
            wire,
            incoming,
            buffer: first,
            closed: false,
            asks: 1_000_000,
            leave_on_drop: true,
        }
    }

    /// Sends sound as binary messages (WebSocket).
    pub fn set_binary_sound(&mut self) {
        if let Wire::Ws(wire) = &mut self.wire {
            wire.binary_sound = true;
        }
    }

    /// Opens the stream again after event `last` (`Last-Event-ID`, server-sent events).
    pub async fn resume_stream(&mut self, last: u64) {
        if let Wire::Sse(wire) = &mut self.wire {
            self.incoming = wire.stream(Some(last)).await;
            self.closed = false;
        }
    }

    /// The HTTP session's id (server-sent events and long polling).
    pub fn session_id(&self) -> Option<String> {
        match &self.wire {
            Wire::Sse(wire) => Some(wire.session.clone()),
            Wire::Ws(_) | Wire::Grpc(_) => None,
        }
    }

    /// Goes away without leaving, as a client whose connection dropped.
    pub fn abandon(mut self) {
        self.leave_on_drop = false;
    }

    /// Takes everything up to `synced`, the closing message or the end.
    async fn barrier(&mut self) {
        if self.closed {
            return;
        }
        self.asks += 1;
        let ask = self.asks;
        if !self.wire.sync(ask).await {
            return self.drain_to_end().await;
        }
        loop {
            match tokio::time::timeout(WAIT, self.incoming.recv()).await {
                Ok(Some(Incoming::In(In::Synced(synced)))) if synced == ask => return,
                Ok(Some(Incoming::In(In::Message(message)))) => {
                    if self.take(message) {
                        return;
                    }
                }
                Ok(Some(Incoming::In(In::Synced(_) | In::Refused(_)))) => {}
                Ok(Some(Incoming::End) | None) | Err(_) => {
                    self.closed = true;
                    return;
                }
            }
        }
    }

    /// Keeps a message; true when it closes the session.
    fn take(&mut self, message: ServerMessage) -> bool {
        let last = matches!(
            message,
            ServerMessage::Closed(_) | ServerMessage::GoAway { .. }
        );
        self.buffer.push(message);
        self.closed |= last;
        last
    }

    /// Takes everything until the stream ends.
    async fn drain_to_end(&mut self) {
        loop {
            match tokio::time::timeout(WAIT, self.incoming.recv()).await {
                Ok(Some(Incoming::In(In::Message(message)))) => {
                    let _last = self.take(message);
                }
                Ok(Some(Incoming::In(_))) => {}
                Ok(Some(Incoming::End) | None) | Err(_) => break,
            }
        }
        self.closed = true;
    }

    /// Sends a command and waits until it was taken.
    pub async fn send_async(&mut self, message: ClientMessage) {
        if self.closed {
            return;
        }
        let answers = self.wire.command(&message).await;
        self.buffer.extend(answers);
        self.barrier().await;
    }

    /// Everything that came, after a sync.
    pub async fn receive_async(&mut self) -> Vec<ServerMessage> {
        self.barrier().await;
        std::mem::take(&mut self.buffer)
    }

    /// Everything that comes until the session ends (its last message or the stream's end),
    /// asking for nothing: a session the server ends by itself (`goAway`).
    pub async fn until_end(&mut self) -> Vec<ServerMessage> {
        self.drain_to_end().await;
        self.leave_on_drop = false;
        std::mem::take(&mut self.buffer)
    }

    /// Leaves and waits for the end, so the server has detached the client.
    pub async fn leave_async(&mut self) {
        self.wire.leave().await;
        self.drain_to_end().await;
        self.leave_on_drop = false;
    }
}

impl Connection for Client {
    fn send(&mut self, message: ClientMessage) {
        let handle = self.handle.clone();
        handle.block_on(self.send_async(message));
    }

    fn receive(&mut self) -> Vec<ServerMessage> {
        let handle = self.handle.clone();
        handle.block_on(self.receive_async())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.leave_on_drop && Handle::try_current().is_err() {
            let handle = self.handle.clone();
            handle.block_on(self.leave_async());
        }
    }
}

/// Which transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grpc,
    Ws,
    Sse,
    Poll,
}

/// Connects a client of a transport.
pub async fn connect(
    kind: Kind,
    target: Target,
    bearer: &str,
    hello: &Hello,
    known: &[Settings],
) -> Result<Client, Refusal> {
    let handle = Handle::current();
    match kind {
        Kind::Grpc => grpc::open(target, bearer, hello, known).await,
        Kind::Ws => ws::open(target, bearer, hello, known).await,
        Kind::Sse => sse::open(target, bearer, hello, (known, false)).await,
        Kind::Poll => sse::open(target, bearer, hello, (known, true)).await,
    }
    .map(|(wire, incoming, first)| Client::new(handle, wire, incoming, first))
}

/// A transport of the contract suite over real sockets.
pub struct Over {
    pub kind: Kind,
    pub version: Version,
    pub tls: bool,
    pub runtime: Arc<Runtime>,
    pub server: Option<TestServer>,
    pub known: Vec<Settings>,
}

impl Over {
    /// A transport on its own runtime; the fixture's profile is the settings it knows.
    pub fn new(kind: Kind, version: Version, tls: bool) -> Over {
        let profile = shruti_server::contract::fixture::profile().unwrap();
        Over {
            kind,
            version,
            tls,
            runtime: super::server::runtime(),
            server: None,
            known: vec![profile.settings().clone()],
        }
    }
}

impl Transport for Over {
    fn serve(&mut self, hub: &Hub) {
        self.server = Some(start(&self.runtime, hub, self.tls));
    }

    fn connect(&mut self, caller: &Caller, hello: &Hello) -> Result<Box<dyn Connection>, Refusal> {
        let address = self.server.as_ref().map(|server| server.address).unwrap();
        let target = Target {
            address,
            version: self.version,
            tls: self.tls,
        };
        let connecting = connect(self.kind, target, &caller.principal, hello, &self.known);
        let client = self.runtime.block_on(connecting)?;
        Ok(Box::new(client))
    }
}
