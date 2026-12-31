//! The server the binary runs from a checked config: the hub with its journal, random ids, wall
//! clock, access list and recognisers; every listener; the ticker. Its start rebuilds every
//! dictation from its journal before it listens, and says how long that and getting ready took.
//! On a signal or the admin's call it drains ([`crate::drain`]), gives open connections their
//! grace period, and leaves the journal for the next start.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use shruti_native::NativeRecogniser;
use shruti_server::{
    FileJournal, Hub, HubParts, Journal, MemoryJournal, RandomIds, Recovery, SharedClock, WallClock,
};
use tokio::net::TcpListener;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;

use crate::config::{JournalPlan, ListenerPlan, Plan};
use crate::drain::{self, Drained};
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
    served: Arc<Served>,
    drain_grace: Duration,
}

impl Started {
    /// Stops accepting, ends every stream, and waits for the listeners' grace periods.
    pub async fn shutdown(self) {
        let _no_one_listens = self.stop.send(true);
        for task in self.tasks {
            let _finished = task.await;
        }
    }

    /// What the transports share: the hub, the marks, Sankshep.
    #[must_use]
    pub const fn served(&self) -> &Arc<Served> {
        &self.served
    }

    /// The hub it serves.
    #[must_use]
    pub fn hub(&self) -> shruti_server::Hub {
        self.served.hub.clone()
    }

    /// Serves until a signal comes or the admin asks for a drain (`POST /v1/admin/drain`), then
    /// drains ([`crate::drain`]) and stops; how the drain ended. A second signal during the
    /// drain ends it at once ([`Drained::AtOnce`]): the caller then ends the process with the
    /// journal held ([`crate::drain::exit_with_journal_held`]), as the binary does.
    pub async fn until_drained(self, mut signals: mpsc::Receiver<()>) -> Drained {
        let asked = tokio::select! {
            () = drain::next_signal(&mut signals) => None,
            grace = self.served.drain.rung() => grace,
        };
        let began = Instant::now();
        let grace = asked.unwrap_or(self.drain_grace);
        let again = drain::next_signal(&mut signals);
        tokio::pin!(again);
        let how = drain::drain_hub(&self.served, grace, again.as_mut()).await;
        if how == Drained::AtOnce {
            return how;
        }
        self.stop_after_drain(began, how, again).await
    }

    /// Stops the listeners and holds the journal a moment after a drain, unless `again` (a second
    /// signal) comes first; how the drain ended.
    async fn stop_after_drain(
        self,
        began: Instant,
        how: Drained,
        again: Pin<&mut impl Future<Output = ()>>,
    ) -> Drained {
        let (served, hub) = (Arc::clone(&self.served), self.hub());
        let stopped = async move {
            tokio::time::sleep(drain::GO_AWAY_LINGER).await;
            self.shutdown().await;
            let _held = tokio::task::spawn_blocking(move || hub.with_journal_held(|| ())).await;
        };
        tokio::select! {
            biased;
            () = again => return Drained::AtOnce,
            () = stopped => {}
        }
        drain::drained(&served.metrics, began, how);
        how
    }
}

/// Runs the server until a signal comes (each `()` on `signals`, from `SIGTERM` or `SIGINT`) or
/// the admin asks for a drain, then drains and stops. A second signal, or a hearing that outlives
/// the drain's grace, ends the process at once with the journal held.
///
/// # Errors
///
/// Why it did not start.
pub async fn run(plan: Plan, signals: mpsc::Receiver<()>) -> Result<(), StartError> {
    let console = plan.console;
    let started = start(plan).await?;
    for address in &started.addresses {
        log::line("listening", &[("address", address)]);
    }
    if let (true, Some(address)) = (console, started.addresses.first()) {
        log::line("console", &[("url", &format!("http://{address}/"))]);
    }
    let hub = started.hub();
    let how = started.until_drained(signals).await;
    if how != Drained::Quiet {
        drain::exit_with_journal_held(&hub);
    }
    log::line("stopped", &[]);
    Ok(())
}

/// Starts the server.
///
/// # Errors
///
/// Why it did not start.
pub async fn start(mut plan: Plan) -> Result<Started, StartError> {
    let began = Instant::now();
    let nadi = crate::nadi::Nadi::new(plan.nadi.site.clone());
    let metrics = Arc::new(Metrics::with_nadi(nadi));
    log_privacy(&plan);
    let (worlds, marks, sankshep, speakers) = worlds_of(&mut plan, &metrics)?;
    let ready = wait_until_loaded(worlds.natives());
    let access = Arc::new(std::mem::take(&mut plan.access));
    let clock: SharedClock = Arc::new(WallClock::new());
    let settings = std::mem::take(&mut plan.hub);
    let mut parts = HubParts::new(settings, Box::new(worlds), Box::new(RandomIds));
    parts.journal = journal(&plan.journal)?;
    parts.clock = Arc::clone(&clock);
    parts.authorise = access.clone();
    let hub = rebuild(parts, &metrics, &speakers)?;
    let (stop, shutdown) = watch::channel(false);
    let served = served_of(
        ServedParts {
            hub,
            options: serve_options(&plan, ready, access.is_local()),
            identify: access,
            limits: plan.limits,
            shutdown: shutdown.clone(),
            ticker: Arc::new(Notify::new()),
            metrics,
        },
        (marks, sankshep),
    );
    let mut tasks = vec![tokio::spawn(ticker::run(Arc::clone(&served), clock))];
    let addresses = listen_all(&plan, &served, &shutdown, &mut tasks).await?;
    drop(tokio::spawn(note_ready(Arc::clone(&served), began)));
    Ok(Started {
        addresses,
        stop,
        tasks,
        served,
        drain_grace: plan.listen.drain_grace,
    })
}

/// Starts the hub: every dictation its journal holds is rebuilt before anything listens; the
/// counts and the time it took are logged. Each dictation rebuilt times the restart (P13) by its
/// own first resumed frame. The hub's watcher is the metrics, with the speakers' desk beside
/// them when speakers are on; the desk is given the hub once it is started.
fn rebuild(
    mut parts: HubParts,
    metrics: &Arc<Metrics>,
    speakers: &crate::speakers::SpeakersParts,
) -> Result<Hub, StartError> {
    parts.observe = speakers.observer(Arc::clone(metrics));
    let rebuilding = Instant::now();
    let (hub, recovery) = Hub::start(parts).map_err(StartError::Hub)?;
    speakers.connect(&hub);
    log_recovery(&recovery, rebuilding.elapsed());
    metrics.nadi().expect_restart(
        recovery
            .rebuilt
            .iter()
            .map(shruti_server::DictationId::as_str),
    );
    // The traces the rebuilt dictations' sessions came with, noted before the restart.
    for id in &recovery.rebuilt {
        if let Some(trace) = crate::notes::trace_of(&hub, id) {
            metrics.nadi().greeted(id.as_str(), Some(trace), false);
        }
    }
    Ok(hub)
}

/// Notes when the server became ready (its journals rebuilt, it listens, its models loaded),
/// from its start: `shruti_ready_seconds` and a log line. It gives up when the models never load.
async fn note_ready(served: Arc<Served>, began: Instant) {
    let given_up = began.checked_add(MODEL_LOAD_MAX).unwrap_or(began);
    while !served.options.ready.load(Ordering::Relaxed) {
        if Instant::now() >= given_up {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let took = began.elapsed();
    served.metrics.ready_after(took);
    log::line("ready", &[("ms", &drain::millis(took))]);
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
    tasks.extend(crate::nadi::otlp::spawn(plan.nadi.otlp.clone(), served));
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
fn worlds_of(plan: &mut Plan, metrics: &Arc<Metrics>) -> Result<WorldsOf, StartError> {
    let spool = spool_of(plan)?;
    let marks = Arc::new(crate::marks::Marks::default());
    let sankshep = plan
        .sankshep
        .as_ref()
        .map(|sankshep| Arc::new(crate::sankshep::Sankshep::from_plan(sankshep)));
    let speakers = crate::speakers::SpeakersParts::start(plan.kantha.as_ref(), &marks);
    let worlds = plan
        .start_recognisers_with(Arc::clone(metrics), spool)
        .with_marks(Some(Arc::clone(&marks)))
        .with_sankshep(sankshep.clone())
        .with_ears(speakers.ears());
    Ok((worlds, marks, sankshep, speakers))
}

/// The worlds, the marks they keep digests in, Sankshep when the config enables it, and the
/// speakers when it turns them on.
type WorldsOf = (
    crate::worlds::ConfigWorlds,
    Arc<crate::marks::Marks>,
    Option<Arc<crate::sankshep::Sankshep>>,
    crate::speakers::SpeakersParts,
);

/// What the transports share, with these marks, and taking Sankshep parts (and offering them
/// in welcomes) when it is enabled.
fn served_of(
    parts: ServedParts,
    (marks, sankshep): (
        Arc<crate::marks::Marks>,
        Option<Arc<crate::sankshep::Sankshep>>,
    ),
) -> Arc<Served> {
    let served = Served::with_marks(parts, marks);
    if let Some(sankshep) = sankshep {
        let _first = served.sankshep.set(sankshep);
        crate::log::line("sankshep", &[("enabled", &"true")]);
    }
    served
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

/// What the hub found in its journal, as counts, and how long rebuilding took.
fn log_recovery(recovery: &Recovery, took: Duration) {
    let rebuilt = recovery.rebuilt.len();
    let expired = recovery.expired.len();
    let broken = recovery.broken.len();
    let ms = drain::millis(took);
    let fields: [(&str, &dyn std::fmt::Display); 4] = [
        ("rebuilt", &rebuilt),
        ("expired", &expired),
        ("broken", &broken),
        ("ms", &ms),
    ];
    log::line("journal", &fields);
    if recovery.unlisted.is_some() {
        log::line("journal-unlisted", &[]);
    }
}
