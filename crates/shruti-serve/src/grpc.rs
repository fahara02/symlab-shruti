//! The gRPC transport (HTTP/2 only): the `Hub` service of `proto/shruti/v1/shruti.proto`.
//! `Describe` describes the hub; `Session` is one bidirectional stream per session. The caller
//! comes from the `authorization: Bearer` metadata or the peer's address; an unknown caller is
//! refused with `UNAUTHENTICATED` before its hello is read, so it holds nothing. An envelope that
//! does not fit the protocol ends the stream with `INVALID_ARGUMENT`.

use std::pin::Pin;
use std::sync::Arc;

use futures_util::StreamExt as _;
use shruti_server::Caller;
use tokio::sync::oneshot;
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, Streaming};

use crate::duplex::{self, Duplex, Read};
use crate::json::{ClientFrame, Greeting};
use crate::link::{ConnectError, Link};
use crate::nadi::trace::TraceParent;
use crate::proto::messages::{client_frame, description, envelope, refusal, synced, trace_of};
use crate::proto::v1::hub_server::{Hub, HubServer};
use crate::proto::v1::{ClientEnvelope, DescribeRequest, Description, ServerEnvelope};
use crate::pump::Outgoing;
use crate::served::{Peer, Served};

/// The stream of a session's envelopes.
pub type Envelopes = Pin<Box<dyn Stream<Item = Result<ServerEnvelope, Status>> + Send>>;

/// The `Hub` service on a server's shared state.
#[derive(Clone)]
pub struct HubService {
    served: Arc<Served>,
}

impl HubService {
    /// The service, as tonic serves it, with the server's message size limit.
    #[must_use]
    pub fn server(served: Arc<Served>) -> HubServer<HubService> {
        let bytes_max = served.limits.message_bytes_max;
        HubServer::new(HubService { served }).max_decoding_message_size(bytes_max)
    }

    /// The caller of a request.
    fn caller<T>(&self, request: &Request<T>) -> Option<Caller> {
        let headers = request.metadata().clone().into_headers();
        let peer = request.extensions().get::<Peer>().copied();
        self.served.caller(&headers, peer)
    }
}

#[tonic::async_trait]
impl Hub for HubService {
    async fn describe(
        &self,
        request: Request<DescribeRequest>,
    ) -> Result<Response<Description>, Status> {
        if self.caller(&request).is_none() {
            return Err(Status::unauthenticated("no known caller"));
        }
        Ok(Response::new(description(&self.served.hub.describe())))
    }

    type SessionStream = Envelopes;

    async fn session(
        &self,
        request: Request<Streaming<ClientEnvelope>>,
    ) -> Result<Response<Envelopes>, Status> {
        let Some(caller) = self.caller(&request) else {
            return Err(Status::unauthenticated("no known caller"));
        };
        let mut stream = request.into_inner();
        let (greeting, trace) = first_hello(&self.served, &mut stream).await?;
        let caller = greeting.caller(caller);
        let resumed = crate::nadi::resumes_speaker(&greeting.hello);
        let hub = &self.served.hub;
        let link = match Link::connect_with(hub, caller, greeting.hello, greeting.join).await {
            Ok(link) => {
                crate::nadi::greeted(&self.served, &link, trace, resumed);
                link
            }
            Err(ConnectError::Refused(refused)) => return Ok(only(refusal(refused))),
            Err(ConnectError::Broken) => return Err(Status::internal("the hub's call broke")),
        };
        Ok(Response::new(start(Arc::clone(&self.served), link, stream)))
    }
}

/// Waits for the hello, within the time limit; with its `traceparent` when one fits.
async fn first_hello(
    served: &Served,
    stream: &mut Streaming<ClientEnvelope>,
) -> Result<(Greeting, Option<TraceParent>), Status> {
    let first = tokio::time::timeout(served.limits.hello_timeout, stream.message()).await;
    let envelope = match first {
        Ok(Ok(Some(envelope))) => envelope,
        Ok(Ok(None)) => return Err(Status::invalid_argument("expected a hello")),
        Ok(Err(status)) => return Err(status),
        Err(_late) => return Err(Status::deadline_exceeded("no hello in time")),
    };
    let trace = trace_of(&envelope);
    match client_frame(envelope) {
        Ok(ClientFrame::Hello(greeting)) => Ok((greeting, trace)),
        Ok(ClientFrame::Command(_) | ClientFrame::Sync(_)) => {
            Err(Status::invalid_argument("expected a hello first"))
        }
        Err(problem) => Err(Status::invalid_argument(problem.0)),
    }
}

/// A stream of one envelope.
fn only(envelope: ServerEnvelope) -> Response<Envelopes> {
    let stream: Envelopes = Box::pin(tokio_stream::once(Ok(envelope)));
    Response::new(stream)
}

/// Starts the pump and the reader of a session; the stream of its envelopes.
fn start(served: Arc<Served>, link: Link, stream: Streaming<ClientEnvelope>) -> Envelopes {
    let Duplex { pump, control, out } = Duplex::new(&served, &link);
    let reads = stream.map(read);
    let (left, left_in) = oneshot::channel::<()>();
    drop(tokio::spawn(async move {
        duplex::run(served, link, (pump, control), reads).await;
        let _no_one_waits = left.send(());
    }));
    let messages = ReceiverStream::new(out)
        .map(|outgoing| match outgoing {
            // gRPC's messages have no place for marks yet: the phrase goes as it is.
            Outgoing::Message(message) | Outgoing::Marked(message, _) => Ok(envelope(&message)),
            Outgoing::Synced(ask) => Ok(synced(ask)),
            Outgoing::Problem(problem) => Err(Status::invalid_argument(problem)),
        })
        // A message gRPC has no place for yet (`speakers`) is not sent as an empty envelope.
        .filter(|sent| std::future::ready(!matches!(sent, Ok(ServerEnvelope { message: None }))));
    // The stream ends only once the client is detached, so a client that saw it end may attach
    // again at once.
    let detached = futures_util::stream::once(async move {
        let _either_way = left_in.await;
    })
    .filter_map(|()| async { None });
    Box::pin(messages.chain(detached))
}

/// One envelope of the client, as the reading half sees it.
fn read(envelope: Result<ClientEnvelope, Status>) -> Read {
    match envelope.map(client_frame) {
        Ok(Ok(ClientFrame::Command(command))) => Read::Command(command),
        Ok(Ok(ClientFrame::Sync(ask))) => Read::Sync(ask),
        Ok(Ok(ClientFrame::Hello(_))) => Read::Problem("a session has one hello".to_owned()),
        Ok(Err(problem)) => Read::Problem(format!("expected {}", problem.0)),
        Err(_broken) => Read::Leave,
    }
}
