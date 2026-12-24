//! What a server refuses before it spends anything on a request: a host other than this
//! computer's under `allow-local`, a WebSocket from a foreign page, an unknown caller's socket or
//! stream; and what it takes back: a connection with nothing under way, a peer's connections
//! past its share, a WebSocket that stopped answering pings. The numbers on the main listener
//! are for the role `metrics` only.

#![allow(
    unused_results,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::wildcard_enum_match_arm
)]

mod harness;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use harness::raw;
use harness::server::{BearerIsPrincipal, Custom, TestServer, runtime, start_custom};
use shruti_serve::listen::ConnectionLimits;
use shruti_serve::{Access, Identify, ServeOptions};
use shruti_server::Role;
use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings};
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

/// A server as the test chose, on the fixture's hub.
fn serve(runtime: &Runtime, fixture: &Fixture, custom: Custom) -> TestServer {
    start_custom(runtime, &fixture.hub, custom)
}

/// A server under `allow-local`.
fn local(runtime: &Runtime, fixture: &Fixture) -> TestServer {
    let custom = Custom {
        options: ServeOptions {
            local_only: true,
            ..ServeOptions::default()
        },
        ..Custom::new(Arc::new(Access::deny_all().allow_local()))
    };
    serve(runtime, fixture, custom)
}

/// The status of a WebSocket upgrade with these headers.
async fn upgrade(address: SocketAddr, headers: &[(&'static str, String)]) -> u16 {
    let mut request = format!("ws://{address}/v1/ws")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("sec-websocket-protocol", "shruti.v1".parse().unwrap());
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    let stream = TcpStream::connect(address).await.unwrap();
    match tokio_tungstenite::client_async(request, stream).await {
        Ok((_socket, response)) => response.status().as_u16(),
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => response.status().as_u16(),
        Err(other) => panic!("{other}"),
    }
}

/// The status of a plain request with this `Host`.
async fn status_with_host(address: SocketAddr, path: &str, host: &str) -> u16 {
    let head = raw::head("GET", path, host, None, 0);
    let mut stream = raw::send(address, &head, b"").await;
    raw::read_head(&mut stream).await.0
}

// covers: REQ-SERVE-020
#[test]
fn under_allow_local_only_a_loopback_host_is_served() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let server = local(&runtime, &fixture);
    let address = server.address;
    let port = address.port();
    for host in [address.to_string(), format!("localhost:{port}")] {
        let status = runtime.block_on(status_with_host(address, "/healthz", &host));
        assert_eq!(status, 200, "{host}");
    }
    for host in [format!("evil.example:{port}"), "rebound.example".to_owned()] {
        let status = runtime.block_on(status_with_host(address, "/healthz", &host));
        assert_eq!(status, 403, "{host}");
        let status = runtime.block_on(status_with_host(address, "/v1/describe", &host));
        assert_eq!(status, 403, "{host}");
    }
}

// covers: REQ-SERVE-021
#[test]
fn under_allow_local_a_websocket_from_a_foreign_page_is_refused() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let server = local(&runtime, &fixture);
    let address = server.address;
    let foreign = [("origin", "http://evil.example".to_owned())];
    assert_eq!(runtime.block_on(upgrade(address, &foreign)), 403);
    let other_port = [("origin", format!("http://127.0.0.1:{}", address.port() + 1))];
    assert_eq!(runtime.block_on(upgrade(address, &other_port)), 403);
    let own = [("origin", format!("http://{address}"))];
    assert_eq!(runtime.block_on(upgrade(address, &own)), 101);
    assert_eq!(
        runtime.block_on(upgrade(address, &[])),
        101,
        "no page, no origin"
    );
}

// covers: REQ-SERVE-021
#[test]
fn listed_origins_may_open_a_websocket_and_others_may_not() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let custom = Custom {
        options: ServeOptions {
            allowed_origins: vec!["https://app.example".to_owned()],
            ..ServeOptions::default()
        },
        ..Custom::new(Arc::new(BearerIsPrincipal))
    };
    let server = serve(&runtime, &fixture, custom);
    let address = server.address;
    let token = ("authorization", "Bearer desk".to_owned());
    let listed = [token.clone(), ("origin", "https://app.example".to_owned())];
    assert_eq!(runtime.block_on(upgrade(address, &listed)), 101);
    let foreign = [token, ("origin", "https://evil.example".to_owned())];
    assert_eq!(runtime.block_on(upgrade(address, &foreign)), 403);
}

// covers: REQ-SERVE-025
#[test]
fn an_unknown_caller_holds_no_socket_and_no_stream() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let server = serve(&runtime, &fixture, Custom::new(Arc::new(BearerIsPrincipal)));
    let address = server.address;
    assert_eq!(runtime.block_on(upgrade(address, &[])), 401);
    let code = runtime.block_on(async {
        use shruti_serve::proto::v1::ClientEnvelope;
        use shruti_serve::proto::v1::hub_client::HubClient;
        let target = harness::net::Target {
            address,
            version: harness::net::Version::Two,
            tls: false,
        };
        let mut client = HubClient::new(harness::grpc::channel(target).await);
        let (_sender, receiver) = tokio::sync::mpsc::channel::<ClientEnvelope>(1);
        let stream = tokio_stream::wrappers::ReceiverStream::new(receiver);
        let answered = tokio::time::timeout(Duration::from_secs(5), client.session(stream)).await;
        answered
            .expect("answered before any hello")
            .unwrap_err()
            .code()
    });
    assert_eq!(code, tonic::Code::Unauthenticated);
}

/// A server whose connections may be quiet for 300 ms and whose peers may hold two each.
fn tight(runtime: &Runtime, fixture: &Fixture) -> TestServer {
    let custom = Custom {
        connection: ConnectionLimits {
            idle_timeout: Duration::from_millis(300),
            connections_per_peer_max: 2,
        },
        ..Custom::new(Arc::new(BearerIsPrincipal))
    };
    serve(runtime, fixture, custom)
}

// covers: REQ-SERVE-023
#[test]
fn a_connection_with_nothing_under_way_is_closed() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let server = tight(&runtime, &fixture);
    let address = server.address;
    runtime.block_on(async {
        let mut silent = TcpStream::connect(address).await.unwrap();
        assert!(
            raw::ends_within(&mut silent, Duration::from_secs(3)).await,
            "HTTP/1.1 with no request"
        );
        let head = raw::head("GET", "/healthz", &address.to_string(), None, 0);
        let mut kept = raw::send(address, &head, b"").await;
        assert_eq!(raw::read_head(&mut kept).await.0, 200);
        assert!(
            raw::ends_within(&mut kept, Duration::from_secs(3)).await,
            "HTTP/1.1 kept alive after its request"
        );
        let mut two = TcpStream::connect(address).await.unwrap();
        two.write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\x00\x00\x00\x04\x00\x00\x00\x00\x00")
            .await
            .unwrap();
        assert!(
            raw::ends_within(&mut two, Duration::from_secs(3)).await,
            "HTTP/2 with no stream"
        );
    });
}

// covers: REQ-SERVE-023
#[test]
fn a_stream_under_way_keeps_its_connection() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    let server = tight(&runtime, &fixture);
    let address = server.address;
    runtime.block_on(async {
        let hello = serde_json::json!({ "kind": "open", "profile": PROFILE, "role": "speaker" })
            .to_string();
        let host = address.to_string();
        let head = raw::head("POST", "/v1/sessions", &host, Some("speaker"), hello.len());
        let mut opened = raw::send(address, &head, hello.as_bytes()).await;
        let (status, rest) = raw::read_head(&mut opened).await;
        assert_eq!(status, 201);
        let (more, _ended) = raw::read_for(&mut opened, Duration::from_millis(200)).await;
        let body = rest + &more;
        let session = body.split("\"session\":\"").nth(1).unwrap();
        let session = session.split('"').next().unwrap().to_owned();
        let path = format!("/v1/sessions/{session}/events");
        let head = raw::head("GET", &path, &host, Some("speaker"), 0);
        let mut stream = raw::send(address, &head, b"").await;
        assert_eq!(raw::read_head(&mut stream).await.0, 200);
        let (_seen, ended) = raw::read_for(&mut stream, Duration::from_secs(1)).await;
        assert!(!ended, "a stream of server-sent events is under way");
    });
}

// covers: REQ-SERVE-024
#[test]
fn a_peer_past_its_share_of_connections_is_closed_at_once() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let custom = Custom {
        connection: ConnectionLimits {
            connections_per_peer_max: 2,
            ..ConnectionLimits::default()
        },
        ..Custom::new(Arc::new(BearerIsPrincipal))
    };
    let server = serve(&runtime, &fixture, custom);
    let address = server.address;
    runtime.block_on(async {
        let first = TcpStream::connect(address).await.unwrap();
        let mut second = TcpStream::connect(address).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut third = TcpStream::connect(address).await.unwrap();
        assert!(raw::ends_within(&mut third, Duration::from_secs(2)).await);
        assert!(!raw::ends_within(&mut second, Duration::from_millis(300)).await);
        drop(first);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let head = raw::head("GET", "/healthz", &address.to_string(), None, 0);
        let mut again = raw::send(address, &head, b"").await;
        assert_eq!(raw::read_head(&mut again).await.0, 200);
    });
}

// covers: REQ-SERVE-026
#[test]
fn a_websocket_that_stops_answering_pings_is_closed() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    fixture.access.allow("speaker", Role::Speaker);
    fixture.access.allow("viewer", Role::Viewer);
    let speaker = fixture
        .hub
        .open(
            &shruti_server::Caller::new("speaker"),
            PROFILE,
            Role::Speaker,
        )
        .unwrap();
    let custom = Custom {
        options: ServeOptions {
            websocket_ping: Duration::from_millis(200),
            ..ServeOptions::default()
        },
        ..Custom::new(Arc::new(BearerIsPrincipal))
    };
    let server = serve(&runtime, &fixture, custom);
    let address = server.address;
    let attach = serde_json::json!({
        "kind": "attach", "dictationId": speaker.dictation().as_str(), "role": "viewer",
        "receivedSeq": 0
    })
    .to_string();
    let (answering, silent) = runtime.block_on(async {
        let mut answering = viewer(address, &attach).await;
        let mut silent = viewer(address, &attach).await;
        // One reads (and so answers every ping); the other reads nothing for a while.
        let reading = async {
            let until = tokio::time::Instant::now() + Duration::from_secs(1);
            let mut closed = false;
            while let Ok(next) = tokio::time::timeout_at(until, answering.next()).await {
                if matches!(next, None | Some(Ok(Message::Close(_)) | Err(_))) {
                    closed = true;
                    break;
                }
            }
            closed
        };
        let answering_closed = reading.await;
        let mut silent_closed = false;
        let until = tokio::time::Instant::now() + Duration::from_secs(2);
        while let Ok(next) = tokio::time::timeout_at(until, silent.next()).await {
            if matches!(next, None | Some(Ok(Message::Close(_)) | Err(_))) {
                silent_closed = true;
                break;
            }
        }
        (answering_closed, silent_closed)
    });
    assert!(!answering, "a socket that answers stays open");
    assert!(silent, "a socket that stopped answering is closed");
}

/// A viewer's socket after its hello and welcome.
async fn viewer(
    address: SocketAddr,
    attach: &str,
) -> tokio_tungstenite::WebSocketStream<TcpStream> {
    let mut request = format!("ws://{address}/v1/ws")
        .into_client_request()
        .unwrap();
    let headers = request.headers_mut();
    headers.insert("sec-websocket-protocol", "shruti.v1".parse().unwrap());
    headers.insert("authorization", "Bearer viewer".parse().unwrap());
    let stream = TcpStream::connect(address).await.unwrap();
    let (mut socket, _response) = tokio_tungstenite::client_async(request, stream)
        .await
        .unwrap();
    socket.send(Message::text(attach.to_owned())).await.unwrap();
    let first = socket.next().await.unwrap().unwrap();
    assert!(first.to_text().unwrap().contains("welcome"), "{first:?}");
    socket
}

// covers: REQ-SERVE-030
#[test]
fn the_numbers_on_the_main_listener_are_for_the_metrics_role_only() {
    let runtime = runtime();
    let fixture = Fixture::new(hub_settings()).unwrap();
    let mut access = Access::deny_all();
    access
        .grant(
            "desk",
            "secret-d",
            &[Role::Speaker, Role::Editor, Role::Viewer],
        )
        .unwrap();
    access.grant("monitor", "secret-m", &[]).unwrap();
    access.allow_metrics("monitor");
    let identify: Arc<dyn Identify> = Arc::new(access);
    let server = serve(&runtime, &fixture, Custom::new(identify));
    let address = server.address;
    let scrape = |token: &str| {
        runtime.block_on(async {
            let head = raw::head("GET", "/metrics", &address.to_string(), Some(token), 0);
            let mut stream = raw::send(address, &head, b"").await;
            raw::read_head(&mut stream).await.0
        })
    };
    assert_eq!(scrape("secret-d"), 403);
    assert_eq!(scrape("unknown"), 403);
    assert_eq!(scrape("secret-m"), 200);
}
