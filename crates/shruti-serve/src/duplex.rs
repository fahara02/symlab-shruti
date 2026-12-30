//! A session on a two-way stream (gRPC, WebSocket): a pump writes the hub's messages, and the
//! reading half sends the client's commands one at a time, in the order they came, and passes
//! syncs, problems and leaving to the pump. The session ends when the client goes, the pump
//! stops (the session closed, the client is too slow, the server shuts down), or the client sends
//! something that does not fit.

use std::sync::Arc;

use futures_util::{Stream, StreamExt as _};
use shruti_server::{ClientMessage, ServerMessage};
use tokio::sync::mpsc;

use crate::link::Link;
use crate::pump::{Control, Outgoing, Pump};
use crate::served::{CONTROL_MESSAGES_MAX, Served};

/// One message read from a client, as the reading half sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// A command for the dictation.
    Command(ClientMessage),
    /// A sync.
    Sync(u64),
    /// A message the transport answers itself, after everything queued (`lostOnDevice`).
    Reply(ServerMessage),
    /// Something that does not fit; the session ends after saying so.
    Problem(String),
    /// The client left or its connection ended.
    Leave,
    /// Nothing for the session (a ping).
    Nothing,
}

impl Read {
    /// What the pump must do; `None` for commands and nothing.
    fn control(self) -> Option<Control> {
        match self {
            Read::Sync(ask) => Some(Control::Sync(ask)),
            Read::Reply(message) => Some(Control::Reply(message)),
            Read::Problem(problem) => Some(Control::Problem(problem)),
            Read::Leave => Some(Control::Leave),
            Read::Command(_) | Read::Nothing => None,
        }
    }
}

/// A session's pump, the handle to ask it things, and what it writes.
pub struct Duplex {
    /// The pump, not yet running.
    pub pump: Pump,
    /// Requests to the pump.
    pub control: mpsc::Sender<Control>,
    /// What the pump writes, for the transport to send.
    pub out: mpsc::Receiver<Outgoing>,
}

impl Duplex {
    /// The channels of a new session on a link.
    #[must_use]
    pub fn new(served: &Served, link: &Link) -> Duplex {
        let (control, control_in) = mpsc::channel(CONTROL_MESSAGES_MAX);
        let (out, out_in) = mpsc::channel(served.limits.channel_messages_max);
        let pump = Pump {
            link: link.clone(),
            control: control_in,
            out,
            shutdown: served.shutdown.clone(),
            marks: std::sync::Arc::clone(&served.marks),
        };
        Duplex {
            pump,
            control,
            out: out_in,
        }
    }
}

/// Runs a session: the pump on its own task, the reading half here; detaches at the end.
pub async fn run<Reads>(
    served: Arc<Served>,
    link: Link,
    (pump, control): (Pump, mpsc::Sender<Control>),
    reads: Reads,
) where
    Reads: Stream<Item = Read> + Unpin,
{
    let pumping = tokio::spawn(pump.run(served.pump_settings(true)));
    read_all(&served, &link, reads, control).await;
    let _pumped = pumping.await;
    link.leave().await;
}

/// Reads until the client goes, sends something wrong, or the pump stops.
async fn read_all<Reads>(
    served: &Served,
    link: &Link,
    mut reads: Reads,
    control: mpsc::Sender<Control>,
) where
    Reads: Stream<Item = Read> + Unpin,
{
    while let Some(read) = next(&mut reads, &control).await {
        if let Read::Command(command) = read {
            let _in_the_queue = served.send(link, command).await;
            continue;
        }
        let Some(request) = read.control() else {
            continue;
        };
        let last = !matches!(request, Control::Sync(_) | Control::Reply(_));
        let _pump_gone = control.send(request).await;
        if last {
            return;
        }
    }
}

/// The next message, or `None` once the pump has stopped. An ended stream is leaving.
async fn next<Reads>(reads: &mut Reads, control: &mpsc::Sender<Control>) -> Option<Read>
where
    Reads: Stream<Item = Read> + Unpin,
{
    tokio::select! {
        read = reads.next() => Some(read.unwrap_or(Read::Leave)),
        () = control.closed() => None,
    }
}
