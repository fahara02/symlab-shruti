//! A graceful drain before a stop (a restart, a deploy), on `SIGTERM` or `SIGINT` or `POST
//! /v1/admin/drain`: `GET /readyz` answers 503 at once (`/healthz` stays 200), so a proxy sends
//! no new connection; a new dictation or session is refused as `draining`; every session gets
//! `goAway { retryAfterMs }` as its last message and its client comes back to the next start;
//! hearings under way get `[server] drain_grace_seconds` to end, so their phrases are journalled;
//! the committer's hold and the spool of forwarded sound stay on disk. Then the listeners stop,
//! the journal is held a moment (no record half written) and the process ends with 0. A second
//! signal ends it at once, after holding the journal.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use shruti_server::Hub;
use tokio::sync::{Notify, mpsc};

use crate::log;
use crate::metrics::Metrics;
use crate::served::Served;

/// How long a client told `goAway`, or refused as `draining`, waits before it comes again.
pub const GO_AWAY_RETRY_MS: u64 = 1_000;
/// The longest grace a drain may ask for (`graceMs`): 10 minutes.
pub const DRAIN_GRACE_MAX: Duration = Duration::from_secs(600);
/// How often a drain looks whether hearings are still under way.
const QUIET_POLL: Duration = Duration::from_millis(20);
/// How long the listeners stay up after every session was told `goAway`, so a client between two
/// requests (long polling) still reads it.
pub const GO_AWAY_LINGER: Duration = Duration::from_millis(250);

/// The admin's call to drain (`POST /v1/admin/drain`), for the server's run to hear.
#[derive(Debug, Default)]
pub struct Bell {
    rung: Notify,
    grace: Mutex<Option<Duration>>,
}

impl Bell {
    /// Asks the server to drain, with this grace for hearings under way (the config's if none).
    pub fn ring(&self, grace: Option<Duration>) {
        *self.grace.lock().unwrap_or_else(PoisonError::into_inner) = grace;
        self.rung.notify_one();
    }

    /// Waits until the bell rang; the grace it asked for.
    pub async fn rung(&self) -> Option<Duration> {
        self.rung.notified().await;
        *self.grace.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The server's phases, for the monitoring numbers: draining now, how long the last drain took,
/// how long the server took from its start to ready (its journals rebuilt, its models loaded).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Phases {
    /// A drain began.
    pub draining: bool,
    /// The last drain, from its start to the end of the server, in ms.
    pub drain_ms: Option<u64>,
    /// From the server's start to ready, in ms.
    pub ready_ms: Option<u64>,
}

impl Metrics {
    /// The phases now.
    #[must_use]
    pub fn phases(&self) -> Phases {
        *self.phases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the phases.
    fn set_phases(&self, change: impl FnOnce(&mut Phases)) {
        change(&mut self.phases.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// The server became ready this long after its start.
    pub fn ready_after(&self, took: Duration) {
        self.set_phases(|phases| phases.ready_ms = Some(millis(took)));
    }
}

/// Whole milliseconds of a duration.
pub(crate) fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// How a drain ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Drained {
    /// Every hearing under way ended within the grace; the listeners stopped.
    Quiet,
    /// A hearing was still under way when the grace was over; the listeners stopped.
    Late,
    /// A second signal came: the server must end at once.
    AtOnce,
}

/// A future that completes on the next signal; never when no signal can come any more.
pub async fn next_signal(signals: &mut mpsc::Receiver<()>) {
    if signals.recv().await.is_none() {
        std::future::pending::<()>().await;
    }
}

/// Drains the hub: refuses new sessions, tells every session `goAway`, and waits for the hearings
/// under way, within `grace`, or until `again` completes (a second signal).
pub async fn drain_hub(
    served: &Arc<Served>,
    grace: Duration,
    again: Pin<&mut impl Future<Output = ()>>,
) -> Drained {
    served.metrics.set_phases(|phases| phases.draining = true);
    let grace_ms = millis(grace);
    log::line("draining", &[("grace_ms", &grace_ms)]);
    let hub = served.hub.clone();
    let quiet = async move {
        let told = hub.clone();
        let _told = tokio::task::spawn_blocking(move || told.drain(GO_AWAY_RETRY_MS)).await;
        until_quiet(&hub).await;
    };
    tokio::select! {
        biased;
        () = again => Drained::AtOnce,
        waited = tokio::time::timeout(grace, quiet) => match waited {
            Ok(()) => Drained::Quiet,
            Err(_late) => Drained::Late,
        },
    }
}

/// Waits until no dictation is busy (no hearing under way).
async fn until_quiet(hub: &Hub) {
    while hub.busy() > 0 {
        tokio::time::sleep(QUIET_POLL).await;
    }
}

/// Notes a drain that ended `began` ago: the number and the log line.
pub fn drained(metrics: &Metrics, began: Instant, how: Drained) {
    let took = millis(began.elapsed());
    metrics.set_phases(|phases| phases.drain_ms = Some(took));
    let busy = match how {
        Drained::Quiet => "none",
        Drained::Late => "late",
        Drained::AtOnce => "cut",
    };
    log::line("drained", &[("ms", &took), ("hearings", &busy)]);
}

/// Holds the journal (no record half written, every one before durable) and ends the process
/// with 0: a second signal, or a hearing that outlived the grace.
pub fn exit_with_journal_held(hub: &Hub) {
    hub.with_journal_held(|| {
        log::line("stopped", &[("at_once", &true)]);
        std::process::exit(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-058
    #[tokio::test]
    async fn the_bell_keeps_a_ring_until_it_is_heard_with_its_grace() {
        let bell = Bell::default();
        bell.ring(Some(Duration::from_millis(1_500)));
        let heard = tokio::time::timeout(Duration::from_secs(1), bell.rung()).await;
        assert_eq!(heard.unwrap(), Some(Duration::from_millis(1_500)));
        let metrics = Metrics::new();
        assert_eq!(metrics.phases(), Phases::default());
        metrics.ready_after(Duration::from_millis(250));
        drained(&metrics, Instant::now(), Drained::Quiet);
        let phases = metrics.phases();
        assert_eq!(phases.ready_ms, Some(250));
        assert!(phases.drain_ms.is_some());
    }
}
