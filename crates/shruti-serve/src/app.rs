//! The server the binary runs from a checked config: the hub with its journal, random ids, wall
//! clock, access list and recognisers; every listener; the ticker. It stops accepting when told
//! to stop, gives open connections their grace period, and leaves the journal for the next start.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use shruti_native::NativeRecogniser;
use shruti_server::{
    FileJournal, Hub, HubParts, Journal, MemoryJournal, RandomIds, Recovery, SharedClock, WallClock,
};
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::config::{JournalPlan, ListenerPlan, Plan};
use crate::listen::{self, ConnectionLimits, Listening, TlsError, tls_acceptor};
use crate::log;
use crate::metrics::Metrics;
use crate::profiles::{PlacerPlan, ProfilePlan, text_leaves};
use crate::served::{ServeOptions, Served, ServedParts};
use crate::{router, ticker};

/// Why the server did not start. No path, no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StartError {
    /// The journal's folder could not be opened.
    Journal,
    /// Hub settings out of range, by name.
    Hub(Vec<&'static str>),
    /// An address could not be bound.
    Bind(SocketAddr),
    /// The TLS files of a listener could not be used.
    Tls(SocketAddr, TlsError),
    /// The folder of forwarded sound (`[admin] sound_spool`) could not be made.
    Spool,
}

/// A running server.
pub struct Started {
    /// The bound addresses, in the order of the config (a port 0 resolved).
    pub addresses: Vec<SocketAddr>,
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl Started {
    /// Stops accepting, ends every stream, and waits for the listeners' grace periods.
    pub async fn shutdown(self) {
        let _no_one_listens = self.stop.send(true);
        for task in self.tasks {
            let _finished = task.await;
        }
    }
}

/// Runs the server until `stop` completes, then shuts it down.
///
/// # Errors
///
/// Why it did not start.
pub async fn run(plan: Plan, stop: impl Future<Output = ()>) -> Result<(), StartError> {
    let console = plan.console;
    let started = start(plan).await?;
    for address in &started.addresses {
        log::line("listening", &[("address", address)]);
    }
    if let (true, Some(address)) = (console, started.addresses.first()) {
        log::line("console", &[("url", &format!("http://{address}/"))]);
    }
    stop.await;
    log::line("stopping", &[]);
    started.shutdown().await;
    log::line("stopped", &[]);
    Ok(())
}

/// Starts the server.
///
/// # Errors
///
/// Why it did not start.
pub async fn start(mut plan: Plan) -> Result<Started, StartError> {
    let metrics = Arc::new(Metrics::new());
    log_privacy(&plan);
    let (worlds, marks) = worlds_of(&mut plan, &metrics)?;
    let ready = wait_until_loaded(worlds.natives());
    let access = Arc::new(std::mem::take(&mut plan.access));
    let local_only = access.is_local();
    let clock: SharedClock = Arc::new(WallClock::new());
    let settings = std::mem::take(&mut plan.hub);
    let mut parts = HubParts::new(settings, Box::new(worlds), Box::new(RandomIds));
    parts.journal = journal(&plan.journal)?;
    parts.clock = Arc::clone(&clock);
    parts.authorise = access.clone();
    parts.observe = metrics.clone();
    let (hub, recovery) = Hub::start(parts).map_err(StartError::Hub)?;
    log_recovery(&recovery);
    let (stop, shutdown) = watch::channel(false);
    let served = Served::with_marks(
        ServedParts {
            hub,
            identify: access,
            limits: plan.limits,
            shutdown: shutdown.clone(),
            ticker: Arc::new(Notify::new()),
            metrics,
            options: serve_options(&plan, ready, local_only),
        },
        marks,
    );
    let mut tasks = vec![tokio::spawn(ticker::run(Arc::clone(&served), clock))];
    let addresses = listen_all(&plan, &served, &shutdown, &mut tasks).await?;
    Ok(Started {
        addresses,
        stop,
        tasks,
    })
}

/// The console page, readiness and the browser checks of the plan.
fn serve_options(plan: &Plan, ready: Arc<AtomicBool>, local_only: bool) -> ServeOptions {
    ServeOptions {
        console: plan.console,
        ready,
        local_only,
        allowed_origins: plan.allowed_origins.clone(),
        websocket_ping: plan.websocket_ping,
    }
}

/// Binds every listener and serves it; the bound addresses.
async fn listen_all(
    plan: &Plan,
    served: &Arc<Served>,
    shutdown: &watch::Receiver<bool>,
    tasks: &mut Vec<JoinHandle<()>>,
) -> Result<Vec<SocketAddr>, StartError> {
    let mut addresses = Vec::new();
    for listener in &plan.listeners {
        let listening = bind(listener, served, plan.listen, plan.connection).await?;
        addresses.push(listening.listener.local_addr().unwrap_or(listener.address));
        tasks.push(tokio::spawn(listen::serve(listening, shutdown.clone())));
    }
    if let Some(address) = plan.metrics_address {
        let listening = bind_metrics(address, served, plan.listen, plan.connection).await?;
        addresses.push(listening.listener.local_addr().unwrap_or(address));
        tasks.push(tokio::spawn(listen::serve(listening, shutdown.clone())));
    }
    if let Some(spool) = plan.admin.as_ref().and_then(|admin| admin.spool.clone()) {
        tasks.push(tokio::spawn(crate::forward::run(spool, Arc::clone(served))));
    }
    if let Some(admin) = plan.admin.clone() {
        let address = admin.listen;
        let listening = bind_admin(admin, served, plan).await?;
        addresses.push(listening.listener.local_addr().unwrap_or(address));
        tasks.push(tokio::spawn(listen::serve(listening, shutdown.clone())));
    }
    Ok(addresses)
}

/// Readiness: true once every native worker has loaded its model (each within its start
/// budget, on the blocking pool); it stays false when one could not.
fn wait_until_loaded(natives: Vec<Arc<Mutex<NativeRecogniser>>>) -> Arc<AtomicBool> {
    let ready = Arc::new(AtomicBool::new(natives.is_empty()));
    if natives.is_empty() {
        return ready;
    }
    let flag = Arc::clone(&ready);
    drop(tokio::task::spawn_blocking(move || {
        let loaded = natives.iter().all(|native| {
            let mut worker = native.lock().unwrap_or_else(PoisonError::into_inner);
            worker.wait_ready(MODEL_LOAD_MAX).is_ok()
        });
        flag.store(loaded, Ordering::Relaxed);
        let event = if loaded {
            "recognisers-ready"
        } else {
            "recognisers-not-ready"
        };
        log::line(event, &[]);
    }));
    ready
}

/// The longest a native worker may take to load its model before the server reports it not
/// ready; its own start budget usually ends sooner.
const MODEL_LOAD_MAX: Duration = Duration::from_secs(300);

/// The journal the plan names.
fn journal(plan: &JournalPlan) -> Result<Box<dyn Journal>, StartError> {
    Ok(match plan {
        JournalPlan::Memory => Box::new(MemoryJournal::new()),
        JournalPlan::Files(folder) => {
            Box::new(FileJournal::open(folder).map_err(|_unusable| StartError::Journal)?)
        }
    })
}

/// Binds one listener, with its TLS.
async fn bind(
    plan: &ListenerPlan,
    served: &Arc<Served>,
    settings: listen::ListenSettings,
    limits: ConnectionLimits,
) -> Result<Listening, StartError> {
    let tls = match &plan.tls {
        Some((certificate, key)) => {
            Some(tls_acceptor(certificate, key).map_err(|why| StartError::Tls(plan.address, why))?)
        }
        None => None,
    };
    let listener = TcpListener::bind(plan.address)
        .await
        .map_err(|_taken| StartError::Bind(plan.address))?;
    Ok(Listening {
        listener,
        tls,
        router: router(Arc::clone(served)),
        settings,
        limits,
    })
}

/// Binds the listener of the monitoring numbers alone.
async fn bind_metrics(
    address: SocketAddr,
    served: &Arc<Served>,
    settings: listen::ListenSettings,
    limits: ConnectionLimits,
) -> Result<Listening, StartError> {
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_taken| StartError::Bind(address))?;
    Ok(Listening {
        listener,
        tls: None,
        router: crate::router::metrics_router(Arc::clone(served)),
        settings,
        limits,
    })
}

/// The recognisers, keeping heard sound in the spool for profiles that forward it, and the marks
/// they keep each heard part's digest in, for the transports to add to its phrase.
fn worlds_of(
    plan: &mut Plan,
    metrics: &Arc<Metrics>,
) -> Result<(crate::worlds::ConfigWorlds, Arc<crate::marks::Marks>), StartError> {
    let spool = spool_of(plan)?;
    let marks = Arc::new(crate::marks::Marks::default());
    let worlds = plan
        .start_recognisers_with(Arc::clone(metrics), spool)
        .with_marks(Some(Arc::clone(&marks)));
    Ok((worlds, marks))
}

/// The spool of forwarded sound (`[admin] sound_spool`), given to the admin plan too.
fn spool_of(plan: &mut Plan) -> Result<Option<Arc<crate::forward::Spool>>, StartError> {
    let hold = std::time::Duration::from_millis(plan.hub.commit_hold_ms.max(60_000));
    let Some(admin) = plan.admin.as_mut() else {
        return Ok(None);
    };
    let Some(folder) = admin.sound_spool.clone() else {
        return Ok(None);
    };
    let spool = crate::forward::Spool::new(folder, admin.sound_spool_bytes_max, hold)
        .map_err(|_cannot| StartError::Spool)?;
    let spool = Arc::new(spool);
    admin.spool = Some(Arc::clone(&spool));
    Ok(Some(spool))
}

/// Binds the host's admin listener (`[admin]`).
async fn bind_admin(
    admin: crate::admin::AdminPlan,
    served: &Arc<Served>,
    plan: &Plan,
) -> Result<Listening, StartError> {
    let address = admin.listen;
    let listener = TcpListener::bind(address)
        .await
        .map_err(|_taken| StartError::Bind(address))?;
    Ok(Listening {
        listener,
        tls: None,
        router: crate::admin::router(Arc::clone(served), admin),
        settings: plan.listen,
        limits: plan.connection,
    })
}

/// Each profile's placer, and whether heard words leave this computer. No key, no address.
fn log_placers(profiles: &[ProfilePlan]) {
    for profile in profiles {
        let placer = match &profile.placer {
            None => "none",
            Some(PlacerPlan::Rules) => "rules",
            #[cfg(feature = "ai-placers")]
            Some(PlacerPlan::Ai(_)) => "ai",
        };
        log::line("profile", &[("name", &profile.name), ("placer", &placer)]);
    }
    if text_leaves(profiles) {
        log::line("heard-words-leave-this-computer", &[("for", &"placement")]);
    } else {
        log::line("heard-words-stay-on-this-computer", &[]);
    }
    let forwarded = profiles
        .iter()
        .filter(|profile| profile.forward.is_some())
        .count();
    if forwarded > 0 {
        log::line("sound-goes-to-the-host", &[("profiles", &forwarded)]);
    }
}

/// What leaves this computer, said once at start: heard words, sound to recognisers and to the
/// host.
fn log_privacy(plan: &Plan) {
    log_placers(&plan.profiles);
    log_sound(&plan.recognisers);
}

/// Whether sound leaves this computer for a recogniser on a server, said once at start.
fn log_sound(recognisers: &std::collections::BTreeMap<String, crate::worlds::MakerPlan>) {
    use crate::worlds::MakerPlan;
    let remote = recognisers
        .values()
        .filter(|plan| matches!(plan, MakerPlan::Http(..) | MakerPlan::HttpJson(..)))
        .count();
    if remote > 0 {
        let fields: [(&str, &dyn std::fmt::Display); 2] =
            [("for", &"recognition"), ("recognisers", &remote)];
        log::line("sound-leaves-this-computer", &fields);
    } else {
        log::line("sound-stays-on-this-computer", &[]);
    }
}

/// What the hub found in its journal, as counts.
fn log_recovery(recovery: &Recovery) {
    let rebuilt = recovery.rebuilt.len();
    let expired = recovery.expired.len();
    let broken = recovery.broken.len();
    let fields: [(&str, &dyn std::fmt::Display); 3] = [
        ("rebuilt", &rebuilt),
        ("expired", &expired),
        ("broken", &broken),
    ];
    log::line("journal", &fields);
    if recovery.unlisted.is_some() {
        log::line("journal-unlisted", &[]);
    }
}
