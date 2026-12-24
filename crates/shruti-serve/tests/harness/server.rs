//! A test server: every transport on 127.0.0.1 with a port of its own, serving a given hub; the
//! bearer token names the caller.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use shruti_serve::listen::{self, ConnectionLimits, ListenSettings, Listening, tls_acceptor};
use shruti_serve::{
    Credentials, Identify, ServeOptions, Served, ServedParts, TransportLimits, router, ticker,
};
use shruti_server::{Caller, Hub, SharedClock};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::{Notify, watch};

/// The token is the principal: the contract suite connects as callers by name.
pub struct BearerIsPrincipal;

impl Identify for BearerIsPrincipal {
    fn identify(&self, credentials: &Credentials<'_>) -> Option<Caller> {
        credentials.bearer.map(Caller::new)
    }
}

/// A certificate for `localhost` and 127.0.0.1, made once per test process.
pub struct TestTls {
    pub certificate_pem: String,
    pub certificate: PathBuf,
    pub key: PathBuf,
}

/// The process's test certificate.
pub fn test_tls() -> &'static TestTls {
    static TLS: OnceLock<TestTls> = OnceLock::new();
    TLS.get_or_init(|| {
        let names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
        let made = rcgen::generate_simple_self_signed(names).unwrap();
        let folder = std::env::temp_dir().join(format!("shruti-serve-tls-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let certificate = folder.join("certificate.pem");
        let key = folder.join("key.pem");
        let certificate_pem = made.cert.pem();
        std::fs::write(&certificate, &certificate_pem).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        TestTls {
            certificate_pem,
            certificate,
            key,
        }
    })
}

/// A running test server; dropping it stops it.
pub struct TestServer {
    pub address: SocketAddr,
    stop: watch::Sender<bool>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _gone = self.stop.send(true);
    }
}

/// Serves the hub on a new port, with TLS when asked.
pub fn start(runtime: &Runtime, hub: &Hub, tls: bool) -> TestServer {
    start_with(runtime, hub, tls, Arc::new(BearerIsPrincipal))
}

/// Serves the hub on a new port with this way of naming callers.
pub fn start_with(
    runtime: &Runtime,
    hub: &Hub,
    tls: bool,
    identify: Arc<dyn Identify>,
) -> TestServer {
    let custom = Custom {
        tls,
        ..Custom::new(identify)
    };
    start_custom(runtime, hub, custom)
}

/// Everything a test may choose of its server.
pub struct Custom {
    pub tls: bool,
    pub identify: Arc<dyn Identify>,
    pub limits: TransportLimits,
    pub options: ServeOptions,
    pub connection: ConnectionLimits,
    /// Runs the ticker on this clock (it also sweeps idle HTTP sessions).
    pub ticker: Option<SharedClock>,
}

impl Custom {
    /// Plain TCP, default limits, no ticker.
    pub fn new(identify: Arc<dyn Identify>) -> Custom {
        Custom {
            tls: false,
            identify,
            limits: TransportLimits::default(),
            options: ServeOptions::default(),
            connection: ConnectionLimits::default(),
            ticker: None,
        }
    }
}

/// Serves the hub on a new port as the test chose.
pub fn start_custom(runtime: &Runtime, hub: &Hub, custom: Custom) -> TestServer {
    runtime.block_on(async {
        let (stop, shutdown) = watch::channel(false);
        let served = Served::new(ServedParts {
            hub: hub.clone(),
            identify: custom.identify,
            limits: custom.limits,
            shutdown: shutdown.clone(),
            ticker: Arc::new(Notify::new()),
            metrics: Arc::new(shruti_serve::Metrics::new()),
            options: custom.options,
        });
        if let Some(clock) = custom.ticker {
            drop(tokio::spawn(ticker::run(Arc::clone(&served), clock)));
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let tls = custom.tls.then(|| {
            let files = test_tls();
            tls_acceptor(&files.certificate, &files.key).unwrap()
        });
        let settings = ListenSettings {
            grace: Duration::from_secs(1),
            ..ListenSettings::default()
        };
        let listening = Listening {
            listener,
            tls,
            router: router(served),
            settings,
            limits: custom.connection,
        };
        drop(tokio::spawn(listen::serve(listening, shutdown)));
        TestServer { address, stop }
    })
}

/// A runtime for one test.
pub fn runtime() -> Arc<Runtime> {
    Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap(),
    )
}
