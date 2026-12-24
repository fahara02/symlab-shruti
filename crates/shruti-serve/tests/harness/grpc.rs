//! A gRPC client over HTTP/2, plain (h2c) or TLS.

use shruti_core::Settings;
use shruti_serve::proto::v1::hub_client::HubClient;
use shruti_serve::proto::v1::{ClientEnvelope, DescribeRequest};
use shruti_server::{ClientMessage, Hello, Refusal, ServerMessage};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint};

use super::client::{Incoming, Wire};
use super::decode::{In, proto};
use super::encode::{command_proto, hello_proto, sync_proto};
use super::net::{Target, WAIT};
use super::server::test_tls;

/// The sending half of a session.
pub struct GrpcWire {
    sender: Option<mpsc::Sender<ClientEnvelope>>,
}

impl GrpcWire {
    pub async fn command(&mut self, message: &ClientMessage) -> Vec<ServerMessage> {
        if let Some(sender) = &self.sender {
            let _maybe_closed = sender.send(command_proto(message)).await;
        }
        Vec::new()
    }

    pub async fn sync(&mut self, ask: u64) -> bool {
        match &self.sender {
            Some(sender) => sender.send(sync_proto(ask)).await.is_ok(),
            None => false,
        }
    }

    /// Ends the client's half of the stream.
    pub fn leave(&mut self) {
        self.sender = None;
    }
}

/// A channel to the target.
pub async fn channel(target: Target) -> Channel {
    let mut endpoint = Endpoint::from_shared(target.origin()).unwrap();
    if target.tls {
        let tls = ClientTlsConfig::new()
            .ca_certificate(Certificate::from_pem(&test_tls().certificate_pem))
            .domain_name("localhost");
        endpoint = endpoint.tls_config(tls).unwrap();
    }
    endpoint.connect().await.unwrap()
}

/// `Describe`, with a bearer token or none.
pub async fn describe(
    target: Target,
    bearer: Option<&str>,
) -> Result<shruti_serve::proto::v1::Description, tonic::Status> {
    let mut client = HubClient::new(channel(target).await);
    let mut request = tonic::Request::new(DescribeRequest {});
    if let Some(bearer) = bearer {
        let value = format!("Bearer {bearer}").parse().unwrap();
        let _none = request.metadata_mut().insert("authorization", value);
    }
    client
        .describe(request)
        .await
        .map(tonic::Response::into_inner)
}

/// Opens a session, says hello, and reads the welcome or the refusal.
pub async fn open(
    target: Target,
    bearer: &str,
    hello: &Hello,
    known: &[Settings],
) -> Result<(Wire, mpsc::UnboundedReceiver<Incoming>, Vec<ServerMessage>), Refusal> {
    let mut client = HubClient::new(channel(target).await);
    let (sender, receiver) = mpsc::channel(64);
    sender.send(hello_proto(hello)).await.unwrap();
    let mut request = tonic::Request::new(ReceiverStream::new(receiver));
    let value = format!("Bearer {bearer}").parse().unwrap();
    let _none = request.metadata_mut().insert("authorization", value);
    let mut stream = client.session(request).await.unwrap().into_inner();
    let first = tokio::time::timeout(WAIT, stream.message()).await.unwrap();
    let welcome = match proto(first.unwrap().unwrap(), known) {
        In::Message(message) => message,
        In::Refused(refusal) => return Err(refusal),
        In::Synced(_) => panic!("synced first"),
    };
    let (out, incoming) = mpsc::unbounded_channel();
    let known = known.to_vec();
    drop(tokio::spawn(async move {
        while let Ok(Some(envelope)) = stream.message().await {
            let _gone = out.send(Incoming::In(proto(envelope, &known)));
        }
        let _gone = out.send(Incoming::End);
    }));
    let wire = GrpcWire {
        sender: Some(sender),
    };
    Ok((Wire::Grpc(wire), incoming, vec![welcome]))
}
