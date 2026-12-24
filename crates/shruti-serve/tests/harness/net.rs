//! Client connections: TCP or TLS (trusting the test certificate), and a small HTTP client for
//! HTTP/1.1 (a connection per request) and HTTP/2 (one connection, many streams).

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::{http1, http2};
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::server::test_tls;

/// How long any wait of a test client may take.
pub const WAIT: Duration = Duration::from_secs(15);

/// A byte stream to the server.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// A boxed byte stream.
pub type Stream = Pin<Box<dyn Io>>;

/// HTTP/1.1 or HTTP/2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    One,
    Two,
}

/// Where and how to connect.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub address: SocketAddr,
    pub version: Version,
    pub tls: bool,
}

impl Target {
    /// `http://` or `https://` and the address.
    pub fn origin(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}", self.address)
    }
}

/// Opens a stream, with TLS and ALPN for the version when asked.
pub async fn connect(target: Target) -> Stream {
    let tcp = TcpStream::connect(target.address).await.unwrap();
    tcp.set_nodelay(true).unwrap();
    if !target.tls {
        return Box::pin(tcp);
    }
    let connector = TlsConnector::from(Arc::new(client_tls(target.version)));
    let name = ServerName::try_from("localhost").unwrap();
    Box::pin(connector.connect(name, tcp).await.unwrap())
}

/// A rustls client that trusts the test certificate only.
#[allow(deprecated)]
pub fn client_tls(version: Version) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    let pem = test_tls().certificate_pem.as_bytes();
    for certificate in rustls_pemfile_like(pem) {
        roots.add(certificate).unwrap();
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = match version {
        Version::One => vec![b"http/1.1".to_vec()],
        Version::Two => vec![b"h2".to_vec()],
    };
    config
}

/// The certificates of a PEM text.
fn rustls_pemfile_like(pem: &[u8]) -> Vec<rustls::pki_types::CertificateDer<'static>> {
    use rustls::pki_types::pem::PemObject as _;
    rustls::pki_types::CertificateDer::pem_slice_iter(pem)
        .map(Result::unwrap)
        .collect()
}

/// An HTTP client.
pub enum Http {
    One(Target),
    Two(Target, http2::SendRequest<Full<Bytes>>),
}

impl Http {
    /// A client; for HTTP/2 its one connection.
    pub async fn new(target: Target) -> Http {
        match target.version {
            Version::One => Http::One(target),
            Version::Two => {
                let stream = connect(target).await;
                let (sender, connection) =
                    http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                        .await
                        .unwrap();
                drop(tokio::spawn(connection));
                Http::Two(target, sender)
            }
        }
    }

    /// Sends a request with a bearer token and a body.
    pub async fn send(
        &mut self,
        method: &str,
        path: &str,
        bearer: &str,
        body: Vec<u8>,
        last_event: Option<u64>,
    ) -> Response<Incoming> {
        let target = match self {
            Http::One(target) | Http::Two(target, _) => *target,
        };
        let uri = match target.version {
            Version::One => path.to_owned(),
            Version::Two => format!("{}{path}", target.origin()),
        };
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {bearer}"));
        if target.version == Version::One {
            request = request.header("host", target.address.to_string());
        }
        if let Some(seq) = last_event {
            request = request.header("last-event-id", seq.to_string());
        }
        let request = request.body(Full::new(Bytes::from(body))).unwrap();
        match self {
            Http::One(target) => {
                let stream = connect(*target).await;
                let (mut sender, connection) =
                    http1::handshake(TokioIo::new(stream)).await.unwrap();
                drop(tokio::spawn(connection));
                sender.send_request(request).await.unwrap()
            }
            Http::Two(_, sender) => sender.send_request(request).await.unwrap(),
        }
    }
}

/// The whole body of a response, as text.
pub async fn text(response: Response<Incoming>) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}
