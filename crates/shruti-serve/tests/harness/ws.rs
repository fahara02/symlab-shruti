//! A WebSocket client over HTTP/1.1 (upgrade) or HTTP/2 (extended CONNECT), plain or TLS.

use futures_util::stream::SplitSink;
use futures_util::{SinkExt as _, StreamExt as _};
use http_body_util::Empty;
use hyper::body::Bytes;
use hyper::client::conn::http2;
use hyper_util::rt::{TokioExecutor, TokioIo};
use shruti_core::Settings;
use shruti_server::{ClientCommand, ClientMessage, Hello, Refusal, ServerMessage};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::protocol::Role;

use super::client::{Incoming, Wire};
use super::decode::{In, json};
use super::encode::{command_json, hello_json, sound_bytes, sync_json};
use super::net::{Stream, Target, Version, WAIT, connect};

/// A socket.
type Socket = WebSocketStream<Stream>;

/// The writing half of a client's socket.
pub struct WsWire {
    sink: SplitSink<Socket, Message>,
    /// Sound as binary messages rather than JSON.
    pub binary_sound: bool,
    /// The HTTP/2 connection's handle, kept while the socket lives.
    _keep: Option<http2::SendRequest<Empty<Bytes>>>,
}

impl WsWire {
    pub async fn command(&mut self, message: &ClientMessage) -> Vec<ServerMessage> {
        let frame = if self.binary_sound && matches!(message.command, ClientCommand::Sound(_)) {
            Message::binary(sound_bytes(message))
        } else {
            Message::text(command_json(message).to_string())
        };
        let _maybe_closed = self.sink.send(frame).await;
        Vec::new()
    }

    pub async fn sync(&mut self, ask: u64) -> bool {
        let text = Message::text(sync_json(ask).to_string());
        self.sink.send(text).await.is_ok()
    }

    pub async fn leave(&mut self) {
        let _maybe_closed = self.sink.send(Message::Close(None)).await;
    }
}

/// Opens a socket for the target.
pub async fn socket(
    target: Target,
    bearer: &str,
) -> (Socket, Option<http2::SendRequest<Empty<Bytes>>>) {
    let stream = connect(target).await;
    match target.version {
        Version::One => {
            let scheme = if target.tls { "wss" } else { "ws" };
            let url = format!("{scheme}://{}/v1/ws", target.address);
            let mut request = url.into_client_request().unwrap();
            let headers = request.headers_mut();
            headers.insert("authorization", format!("Bearer {bearer}").parse().unwrap());
            headers.insert("sec-websocket-protocol", "shruti.v1".parse().unwrap());
            let (socket, _response) = tokio_tungstenite::client_async(request, stream)
                .await
                .unwrap();
            (socket, None)
        }
        Version::Two => {
            let (mut sender, connection) =
                http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                    .await
                    .unwrap();
            drop(tokio::spawn(connection));
            let request = hyper::Request::builder()
                .method(hyper::Method::CONNECT)
                .uri(format!("{}/v1/ws", target.origin()))
                .header("sec-websocket-version", "13")
                .header("sec-websocket-protocol", "shruti.v1")
                .header("authorization", format!("Bearer {bearer}"))
                .extension(hyper::ext::Protocol::from_static("websocket"))
                .body(Empty::<Bytes>::new())
                .unwrap();
            let mut response = sender.send_request(request).await.unwrap();
            assert_eq!(response.status(), 200, "extended CONNECT accepted");
            let upgraded = hyper::upgrade::on(&mut response).await.unwrap();
            let stream: Stream = Box::pin(TokioIo::new(upgraded));
            let socket = WebSocketStream::from_raw_socket(stream, Role::Client, None).await;
            (socket, Some(sender))
        }
    }
}

/// Connects, says hello, and reads the welcome or the refusal.
pub async fn open(
    target: Target,
    bearer: &str,
    hello: &Hello,
    known: &[Settings],
) -> Result<(Wire, mpsc::UnboundedReceiver<Incoming>, Vec<ServerMessage>), Refusal> {
    // An HTTP/2 stream can be reset while it opens; one more try, as a client would.
    let (opened, keep) = socket(target, bearer).await;
    let (mut sink, stream) = opened.split();
    let hello_text = hello_json(hello).to_string();
    let (sink, mut stream, keep) = if sink.send(Message::text(hello_text.clone())).await.is_ok() {
        (sink, stream, keep)
    } else {
        let (opened, keep) = socket(target, bearer).await;
        let (mut sink, stream) = opened.split();
        sink.send(Message::text(hello_text)).await.unwrap();
        (sink, stream, keep)
    };
    let first = tokio::time::timeout(WAIT, stream.next()).await.unwrap();
    let Some(Ok(Message::Text(text))) = first else {
        panic!("no first message");
    };
    let welcome = match json(&serde_json::from_str(text.as_str()).unwrap(), known) {
        In::Message(message) => message,
        In::Refused(refusal) => return Err(refusal),
        In::Synced(_) => panic!("synced first"),
    };
    let (out, incoming) = mpsc::unbounded_channel();
    let known = known.to_vec();
    drop(tokio::spawn(async move {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                Message::Text(text) => {
                    let value = serde_json::from_str(text.as_str()).unwrap();
                    let _gone = out.send(Incoming::In(json(&value, &known)));
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _gone = out.send(Incoming::End);
    }));
    let wire = WsWire {
        sink,
        binary_sound: false,
        _keep: keep,
    };
    Ok((Wire::Ws(wire), incoming, vec![welcome]))
}
