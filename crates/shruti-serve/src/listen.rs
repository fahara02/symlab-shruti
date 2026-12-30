//! One listener for every transport: HTTP/1.1 and HTTP/2 on the same port, told apart by the
//! connection's first bytes (h2c, prior knowledge) or by TLS's ALPN, with WebSocket upgrades on
//! HTTP/1.1 and extended CONNECT on HTTP/2. Connections are bounded, in all and per peer
//! address; a connection with nothing under way for the idle time is closed (see
//! [`crate::connection`]); on shutdown the listener stops accepting and open connections get a
//! grace period to finish.

use std::convert::Infallible;
use std::fs::File;
use std::future::Future;
use std::io::BufReader;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use rustls::ServerConfig;
use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt as _;

use crate::connection::{Activity, Busy, ConnectionActivity, Held, Peers, quiet_for};
use crate::served::Peer;

/// How a listener works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenSettings {
    /// Connections open at once; more wait to be accepted.
    pub connections_max: usize,
    /// How long a client has for the TLS handshake and for a request's headers.
    pub handshake_timeout: Duration,
    /// How long open connections may take to finish after shutdown began.
    pub grace: Duration,
    /// How long hearings under way may take to finish after a drain began (`SIGTERM`, `POST
    /// /v1/admin/drain`), before the server stops (`[server] drain_grace_seconds`).
    pub drain_grace: Duration,
    /// How often HTTP/2 pings an idle connection, and how long it waits for the answer.
    pub keep_alive: Duration,
}

/// Default: 10 000 connections, 10 s for a handshake or headers, 10 s of grace, 20 s for a drain,
/// a ping every 30 s.
impl Default for ListenSettings {
    fn default() -> ListenSettings {
        ListenSettings {
            connections_max: 10_000,
            handshake_timeout: Duration::from_secs(10),
            grace: Duration::from_secs(10),
            drain_grace: DRAIN_GRACE_DEFAULT,
            keep_alive: Duration::from_secs(30),
        }
    }
}

/// How long hearings under way may take after a drain began, unless the config says: 20 s.
pub const DRAIN_GRACE_DEFAULT: Duration = Duration::from_secs(20);

/// What one connection may hold: how long it may stay open with nothing under way, and how many
/// connections one peer address may have open at once (a further one is closed at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionLimits {
    /// How long a connection may have no request, stream or socket under way; 0: no limit.
    pub idle_timeout: Duration,
    /// Connections open at once from one peer address.
    pub connections_per_peer_max: usize,
}

/// The default idle time: 60 s, longer than a client's pause between requests.
pub const IDLE_TIMEOUT_DEFAULT: Duration = Duration::from_secs(60);
/// The default connections per peer: 256, enough for one office behind one address, a fortieth
/// of the default [`ListenSettings::connections_max`]. A host whose clients all come through
/// one proxy raises it.
pub const CONNECTIONS_PER_PEER_MAX_DEFAULT: usize = 256;

/// Default: 60 s idle, 256 connections per peer.
impl Default for ConnectionLimits {
    fn default() -> ConnectionLimits {
        ConnectionLimits {
            idle_timeout: IDLE_TIMEOUT_DEFAULT,
            connections_per_peer_max: CONNECTIONS_PER_PEER_MAX_DEFAULT,
        }
    }
}

/// Why TLS could not be set up. No path and no key material in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TlsError {
    /// The certificate file could not be read, or holds no certificate.
    Certificate,
    /// The key file could not be read, or holds no key.
    Key,
    /// rustls refused the certificate and key.
    Refused,
}

/// A TLS acceptor from PEM files, offering HTTP/2 and HTTP/1.1 by ALPN.
///
/// # Errors
///
/// What could not be read or was refused.
pub fn tls_acceptor(certificate: &Path, key: &Path) -> Result<TlsAcceptor, TlsError> {
    let file = File::open(certificate).map_err(|_unreadable| TlsError::Certificate)?;
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_reader_iter(BufReader::new(file))
        .collect::<Result<_, _>>()
        .map_err(|_bad| TlsError::Certificate)?;
    if chain.is_empty() {
        return Err(TlsError::Certificate);
    }
    let key = PrivateKeyDer::from_pem_file(key).map_err(|_bad| TlsError::Key)?;
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_refused| TlsError::Refused)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|_refused| TlsError::Refused)?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// rustls's crypto on ring, as in `shruti-hear`.
// DEV-003: rustls deprecates the ring provider (no post-quantum key exchange); see the list.
#[expect(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// What one listener serves.
pub struct Listening {
    /// The bound socket.
    pub listener: TcpListener,
    /// TLS on it, or plain HTTP (h2c for HTTP/2).
    pub tls: Option<TlsAcceptor>,
    /// Every transport.
    pub router: Router,
    /// How it works.
    pub settings: ListenSettings,
    /// What one connection and one peer may hold.
    pub limits: ConnectionLimits,
}

/// Serves until `shutdown` becomes true, then gives open connections the grace period.
pub async fn serve(listening: Listening, mut shutdown: watch::Receiver<bool>) {
    let graceful = GracefulShutdown::new();
    let slots = Arc::new(Semaphore::new(listening.settings.connections_max));
    let peers = Arc::new(Peers::default());
    let shared = Arc::new(listening);
    loop {
        let Ok(slot) = Arc::clone(&slots).acquire_owned().await else {
            break;
        };
        let accepted = tokio::select! {
            accepted = shared.listener.accept() => accepted,
            () = crate::pump::stopping(&mut shutdown) => break,
        };
        let Ok((stream, peer)) = accepted else {
            continue;
        };
        let most = shared.limits.connections_per_peer_max;
        let Some(peer_slot) = Peers::take(&peers, peer.ip(), most) else {
            // One peer holds its share already: the connection is closed at once.
            continue;
        };
        let watcher = graceful.watcher();
        let shared = Arc::clone(&shared);
        drop(tokio::spawn(async move {
            connection(&shared, stream, peer, watcher).await;
            drop((slot, peer_slot));
        }));
    }
    let grace = shared.settings.grace;
    let _all_done_or_late = tokio::time::timeout(grace, graceful.shutdown()).await;
}

/// One connection, after its TLS handshake if there is TLS.
async fn connection(
    shared: &Listening,
    stream: TcpStream,
    peer: SocketAddr,
    watcher: hyper_util::server::graceful::Watcher,
) {
    let _no_delay = stream.set_nodelay(true);
    let Some(tls) = &shared.tls else {
        return http(shared, stream, peer, watcher).await;
    };
    let handshake = tokio::time::timeout(shared.settings.handshake_timeout, tls.accept(stream));
    if let Ok(Ok(secured)) = handshake.await {
        http(shared, secured, peer, watcher).await;
    }
}

/// Serves HTTP/1.1 or HTTP/2 on a stream, each request carrying the peer's address and its
/// connection's activity, until the connection ends or has nothing under way for the idle time.
async fn http<Io>(
    shared: &Listening,
    io: Io,
    peer: SocketAddr,
    watcher: hyper_util::server::graceful::Watcher,
) where
    Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let activity = Activity::new();
    let service = marked(shared.router.clone(), peer, Arc::clone(&activity));
    let mut builder = Builder::new(TokioExecutor::new());
    let _http1 = builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(shared.settings.handshake_timeout);
    let _http2 = builder
        .http2()
        .timer(TokioTimer::new())
        .enable_connect_protocol()
        .keep_alive_interval(shared.settings.keep_alive)
        .keep_alive_timeout(shared.settings.keep_alive);
    let serving =
        builder.serve_connection_with_upgrades(TokioIo::new(io), TowerToHyperService::new(service));
    tokio::select! {
        _closed = watcher.watch(serving.into_owned()) => {}
        () = quiet_for(&activity, shared.limits.idle_timeout) => {}
    }
}

/// The router as a connection's service: every request gets the peer's address and the
/// connection's activity, and is under way until its response's body is done or dropped.
fn marked(
    router: Router,
    peer: SocketAddr,
    activity: Arc<Activity>,
) -> impl tower::Service<
    Request<Incoming>,
    Response = axum::response::Response,
    Error = Infallible,
    Future = impl Future<Output = Result<axum::response::Response, Infallible>> + Send,
> + Clone {
    tower::service_fn(move |mut request: Request<Incoming>| {
        let busy = Busy::begin(&activity);
        let extensions = request.extensions_mut();
        let _none = extensions.insert(Peer(peer));
        let _none = extensions.insert(ConnectionActivity(Arc::clone(&activity)));
        let router = router.clone();
        async move {
            let response = router.oneshot(request).await;
            response.map(|response| response.map(|body| Held::body(body, busy)))
        }
    })
}
