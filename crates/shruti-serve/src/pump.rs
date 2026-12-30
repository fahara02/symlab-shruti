//! The writing half of every streaming transport: takes the client's messages from its link when
//! the hub wakes it, and puts them into a bounded channel that the transport turns into frames
//! (gRPC envelopes, WebSocket messages, server-sent events). A client that does not take them
//! within the send time limit is dropped; meanwhile the hub's own bounded queue fills and closes
//! the session as too slow, as the hub says. The reading half asks for syncs and for leaving
//! through a small control channel, in the order it read the client. A pump also stops as soon
//! as nobody reads its channel any more (the client's connection went), so it never keeps a
//! session attached for a client that is gone.

use std::time::Duration;

use shruti_server::{CloseReason, ServerMessage};
use tokio::sync::{mpsc, watch};

use crate::link::Link;

/// What the reading half asks of the writing half.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// Send everything queued, then `synced` with this number.
    Sync(u64),
    /// Send everything queued, then this message (an answer the transport gave itself).
    Reply(ServerMessage),
    /// The client left: send everything queued and the closing message, then stop.
    Leave,
    /// Stop now without a closing message: another stream takes over the session.
    Stop,
    /// The client sent something that does not fit the protocol: say what, then stop.
    Problem(String),
}

/// One thing for the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outgoing {
    /// A message of the hub.
    Message(ServerMessage),
    /// A phrase event with what is known of its part (`label`, `saidAtMs`, `rehomedFrom`,
    /// `soundSha256`), or a `discarded` event with its range and why.
    Marked(ServerMessage, Box<crate::marks::PartMark>),
    /// The answer to a sync.
    Synced(u64),
    /// What did not fit in the client's last message; the stream ends after it.
    Problem(String),
}

/// How a pump works for its transport.
#[derive(Clone, Copy, Debug)]
pub struct PumpSettings {
    /// How long one message may wait for room in the channel to the client.
    pub send_timeout: Duration,
    /// Whether answers and not-allowed messages go into the stream; the HTTP transport gives
    /// them in the response to the command instead.
    pub answers: bool,
}

/// What a pump needs.
pub struct Pump {
    /// The client's session.
    pub link: Link,
    /// Requests of the reading half.
    pub control: mpsc::Receiver<Control>,
    /// The channel to the client.
    pub out: mpsc::Sender<Outgoing>,
    /// Becomes true when the server shuts down.
    pub shutdown: watch::Receiver<bool>,
    /// What clients said about parts, added to their phrases.
    pub marks: std::sync::Arc<crate::marks::Marks>,
}

/// Whether the pump goes on after a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Going,
    Done,
}

impl Flow {
    /// Done, whatever this was.
    const fn and(self, _then: Flow) -> Flow {
        Flow::Done
    }
}

/// What woke a pump.
enum Woke {
    Stop,
    Control(Option<Control>),
    Ready,
}

/// Waits until the server shuts down.
pub async fn stopping(shutdown: &mut watch::Receiver<bool>) {
    let _stopped = shutdown.wait_for(|stopping| *stopping).await;
}

impl Pump {
    /// Runs until the session closes, the client goes (its channel is closed), the reading half
    /// stops it, or the server shuts down. One loop per client, bounded by the session's life.
    pub async fn run(mut self, settings: PumpSettings) {
        let mut flow = Flow::Going;
        while flow == Flow::Going {
            flow = match self.wait().await {
                // What is queued still goes out (a drain's `goAway` last), within the send limit.
                Woke::Stop => self.drain(settings).await.and(Flow::Done),
                Woke::Control(request) => self.on_control(request, settings).await,
                Woke::Ready => self.drain(settings).await,
            };
        }
    }

    /// Waits for the next thing to do.
    async fn wait(&mut self) -> Woke {
        tokio::select! {
            biased;
            () = stopping(&mut self.shutdown) => Woke::Stop,
            () = self.out.closed() => Woke::Stop,
            request = self.control.recv() => Woke::Control(request),
            () = self.link.ready() => Woke::Ready,
        }
    }

    /// Does what the reading half asked.
    async fn on_control(&mut self, request: Option<Control>, settings: PumpSettings) -> Flow {
        let (last, going_on) = match request {
            Some(Control::Sync(ask)) => (Outgoing::Synced(ask), true),
            Some(Control::Reply(message)) => (Outgoing::Message(message), true),
            Some(Control::Leave) => (
                Outgoing::Message(ServerMessage::Closed(CloseReason::Left)),
                false,
            ),
            Some(Control::Problem(problem)) => (Outgoing::Problem(problem), false),
            Some(Control::Stop) => return Flow::Done,
            // The reading half went (an HTTP session ended): send what is queued, the closing
            // message included, and stop.
            None => return self.drain(settings).await.and(Flow::Done),
        };
        self.answer_control(last, going_on, settings).await
    }

    /// Sends what is queued (but not before a problem), then the answer to the request; the
    /// pump goes on after a sync or a reply, and stops after the others.
    async fn answer_control(
        &mut self,
        last: Outgoing,
        going_on: bool,
        settings: PumpSettings,
    ) -> Flow {
        let flow = match last {
            Outgoing::Problem(_) => Flow::Going,
            Outgoing::Message(_) | Outgoing::Marked(..) | Outgoing::Synced(_) => {
                self.drain(settings).await
            }
        };
        if flow == Flow::Done {
            return Flow::Done;
        }
        match self.put(last, settings).await {
            Flow::Going if going_on => Flow::Going,
            Flow::Going | Flow::Done => Flow::Done,
        }
    }

    /// Sends everything queued now; done after the closing message.
    async fn drain(&mut self, settings: PumpSettings) -> Flow {
        while let Some(message) = self.link.pull() {
            let last = matches!(
                message,
                ServerMessage::Closed(_)
                    | ServerMessage::ClosedFor { .. }
                    | ServerMessage::GoAway { .. }
            );
            let answer = matches!(
                message,
                ServerMessage::Answer { .. } | ServerMessage::NotAllowed { .. }
            );
            if (settings.answers || !answer)
                && self.put(self.marked(message), settings).await == Flow::Done
            {
                return Flow::Done;
            }
            if last {
                return Flow::Done;
            }
        }
        Flow::Going
    }

    /// A message as it goes out: a phrase or a discard with its part's marks, when there are some.
    fn marked(&self, message: ServerMessage) -> Outgoing {
        let dictation = self
            .link
            .session()
            .map(|session| session.dictation().as_str().to_owned());
        let mark = match (&message, dictation) {
            (ServerMessage::Event(event), Some(dictation)) => {
                self.marks.of_event(&dictation, event)
            }
            _ => None,
        };
        match mark {
            Some(mark) => Outgoing::Marked(message, Box::new(mark)),
            None => Outgoing::Message(message),
        }
    }

    /// Puts one thing into the channel, within the time limit.
    async fn put(&self, outgoing: Outgoing, settings: PumpSettings) -> Flow {
        match tokio::time::timeout(settings.send_timeout, self.out.send(outgoing)).await {
            Ok(Ok(())) => Flow::Going,
            Ok(Err(_)) | Err(_) => Flow::Done,
        }
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;
    use shruti_server::contract::fixture::{Fixture, PROFILE, cut, frame, hub_settings};
    use shruti_server::{Caller, ClientMessage, Hello, Role};

    /// A speaker and a viewer on a dictation of the fixture.
    async fn speaker_and_viewer(fixture: &Fixture) -> (Link, Link) {
        fixture.access.allow("speaker", Role::Speaker);
        fixture.access.allow("viewer", Role::Viewer);
        let open = Hello::Open {
            profile: PROFILE.to_owned(),
            role: Role::Speaker,
        };
        let speaker = Link::connect(&fixture.hub, Caller::new("speaker"), open)
            .await
            .unwrap();
        let attach = Hello::Attach {
            dictation: speaker.session().unwrap().dictation().clone(),
            role: Role::Viewer,
            received: shruti_core::Seq(0),
        };
        let viewer = Link::connect(&fixture.hub, Caller::new("viewer"), attach)
            .await
            .unwrap();
        (speaker, viewer)
    }

    /// Says one part and reads what the speaker got.
    async fn say(speaker: &Link, part: u32) {
        let ask = u64::from(part) * 2;
        let sound = ClientMessage {
            ask: ask + 1,
            command: frame(part),
        };
        assert!(speaker.send(sound).await.is_ok());
        let cut = ClientMessage {
            ask: ask + 2,
            command: cut(part),
        };
        assert!(speaker.send(cut).await.is_ok());
        while speaker.pull().is_some() {}
    }

    // covers: REQ-SERVE-006
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_that_takes_nothing_is_dropped_and_the_dictation_does_not_wait() {
        let small = shruti_server::HubSettings {
            queue_messages_max: 16,
            resume_events_max: 8,
            ..hub_settings()
        };
        let fixture = Fixture::new(small).unwrap();
        let (speaker, viewer) = speaker_and_viewer(&fixture).await;
        let (_control, control) = mpsc::channel(8);
        let (out, _never_read) = mpsc::channel(1);
        let (_stop, shutdown) = watch::channel(false);
        let link = viewer.clone();
        let pump = Pump {
            link,
            control,
            out,
            shutdown,
            marks: std::sync::Arc::default(),
        };
        let settings = PumpSettings {
            send_timeout: Duration::from_millis(50),
            answers: true,
        };
        let gave_up = tokio::time::timeout(Duration::from_secs(5), pump.run(settings)).await;
        assert!(
            gave_up.is_ok(),
            "the pump drops a client that takes nothing"
        );
        let started = std::time::Instant::now();
        for part in 0..40 {
            say(&speaker, part).await;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the dictation never waits"
        );
        assert_eq!(viewer.closed(), Some(CloseReason::TooSlow));
    }
}
