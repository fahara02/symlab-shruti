//! Nadi, the hub's telemetry: correlation, the device's stats, the budgets (P1 to P17) as
//! Prometheus metrics, typed alerts, and an optional OTLP export. See `docs/nadi.md`.
//!
//! - [`trace`]: the W3C `traceparent` a browser mints per dictation, kept per dictation and sent on
//!   as the hub's own span to the HTTP recognisers, the host's hooks and the committer's pull.
//! - [`stats`]: the browser's `stats` message over its own session, as metrics and for the
//!   committer's pull (`deviceStats`).
//! - [`budgets`] and the families of this module: the budgets with fixed bucket bounds, on the
//!   hub's one exposition, with the host's bounded `site` label and no label per person or
//!   dictation.
//! - [`alert`]: P6 above 0, P7 passed above 0, P13 above 5 s; a recogniser whose key is refused.
//! - [`otlp`]: metrics (and part spans) as OTLP/HTTP JSON, off unless the config turns it on.
//!
//! Everything here lives at the server's edge: the clock is read here, never in the core, and
//! nothing kept or sent is text, sound, a name or a person's id; dictation ids and part numbers
//! go only into traces, logs and the committer's pull, never into metric labels.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::exposition::Family;

pub mod alert;
pub mod budgets;
mod families;
pub mod otlp;
pub mod stats;
pub mod trace;

use alert::{Alert, Alerts, Budget};
use budgets::{Budgets, add};
use otlp::PartSpan;
use stats::{Devices, Report};
use trace::{TraceParent, TraceSource, Traces};

/// Starts of parts, cuts waiting for their ack and resumes kept at most; past it the oldest
/// knowledge is dropped, never the counts.
const TIMINGS_MAX: usize = 4_096;
/// The most part spans waiting for the OTLP export.
const SPANS_MAX: usize = 4_096;

/// When things began, to time the budgets the hub measures itself.
#[derive(Default)]
struct Timing {
    /// The first sound of each open part (P2).
    part_starts: HashMap<(String, u32), Instant>,
    /// Each phrase's cut, by its event's number, until the committer acks it (P3).
    saved: BTreeMap<(String, u64), Instant>,
    /// Speakers attached again, until their first frame (P4, P13).
    resumes: HashMap<String, Instant>,
    /// The dictations the server rebuilt from its journal at its start, each until its own first
    /// resumed frame (P13). Only these time P13: a speaker of a dictation begun since the start
    /// that attaches again (a takeover, a tab handed over, a resend) never does.
    rebuilt: HashSet<String>,
}

/// The hub's telemetry. It lives in [`crate::Metrics`]; share that with `Arc`.
pub struct Nadi {
    site: Option<String>,
    started: Instant,
    spans_on: AtomicBool,
    budgets: Mutex<Budgets>,
    timing: Mutex<Timing>,
    spans: Mutex<Vec<PartSpan>>,
    /// The dictations' traces.
    pub traces: Traces,
    /// Alerts for the committer's pull.
    pub alerts: Alerts,
    /// Devices' reports.
    pub devices: Devices,
}

impl Default for Nadi {
    fn default() -> Nadi {
        Nadi::new(None)
    }
}

impl Nadi {
    /// Telemetry with the host's `site` label, if any (checked by the config).
    #[must_use]
    pub fn new(site: Option<String>) -> Nadi {
        Nadi {
            site,
            started: Instant::now(),
            spans_on: AtomicBool::new(false),
            budgets: Mutex::new(Budgets::default()),
            timing: Mutex::new(Timing::default()),
            spans: Mutex::new(Vec::new()),
            traces: Traces::default(),
            alerts: Alerts::default(),
            devices: Devices::default(),
        }
    }

    /// The `site` label.
    #[must_use]
    pub fn site(&self) -> Option<&str> {
        self.site.as_deref()
    }

    /// Keeps a span per heard part for the OTLP export from now on.
    pub fn keep_spans(&self) {
        self.spans_on.store(true, Ordering::Relaxed);
    }

    /// The server rebuilt these dictations from its journal at its start: the first resumed frame
    /// of each times P13 from the server's start, once.
    pub fn expect_restart<'a>(&self, rebuilt: impl IntoIterator<Item = &'a str>) {
        let mut timing = lock(&self.timing);
        for dictation in rebuilt {
            if timing.rebuilt.len() >= TIMINGS_MAX {
                break;
            }
            let _new = timing.rebuilt.insert(dictation.to_owned());
        }
    }

    /// A session began: keeps the dictation's trace, and notes a speaker that attached again.
    pub fn greeted(&self, dictation: &str, trace: Option<TraceParent>, resumed_speaker: bool) {
        if let Some(trace) = trace {
            self.traces.keep(dictation, trace);
        }
        if resumed_speaker {
            let mut timing = lock(&self.timing);
            bounded(&mut timing.resumes);
            let _before = timing.resumes.insert(dictation.to_owned(), Instant::now());
        }
    }

    /// The `traceparent` the hub sends for a dictation: its own span, when the trace is known.
    #[must_use]
    pub fn traceparent(&self, dictation: &str) -> Option<String> {
        self.traces.hub_span(dictation).map(|span| span.header())
    }

    /// A sound frame of a part came: a part's first frame (offset 0) starts P2; a speaker's first
    /// frame after it attached again ends P4, and P13 when the dictation was rebuilt at the
    /// server's start and this is its first resumed frame.
    pub fn sound(&self, dictation: &str, part: u32, offset: u64) {
        let mut timing = lock(&self.timing);
        if offset == 0 {
            bounded(&mut timing.part_starts);
            let _started = timing
                .part_starts
                .entry((dictation.to_owned(), part))
                .or_insert_with(Instant::now);
        }
        let Some(attached) = timing.resumes.remove(dictation) else {
            return;
        };
        let restarted = timing.rebuilt.remove(dictation);
        drop(timing);
        let mut budgets = lock(&self.budgets);
        budgets
            .back_to_resumed_hub
            .observe(millis(attached.elapsed()));
        if !restarted {
            return;
        }
        let took = millis(self.started.elapsed());
        budgets.restart_to_resumed.observe(took);
        drop(budgets);
        if took > Budget::RestartSlow.limit() {
            self.raise(Alert {
                budget: Budget::RestartSlow,
                value: took,
                dictation: Some(dictation.to_owned()),
                part: Some(part),
            });
        }
    }

    /// One sound frame took this long in the hub (P12).
    pub fn frame_handled(&self, took: Duration) {
        let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        lock(&self.budgets).frame_handling.observe(micros);
    }

    /// Live words of a part were shown: its first ends P2.
    pub fn live_words(&self, dictation: &str, part: u32) {
        let began = lock(&self.timing)
            .part_starts
            .remove(&(dictation.to_owned(), part));
        if let Some(began) = began {
            lock(&self.budgets)
                .speech_to_live_words
                .observe(millis(began.elapsed()));
        }
    }

    /// Live words shown and live words already shown that changed (P17).
    pub fn churn(&self, emitted: u64, rewritten: u64) {
        let mut budgets = lock(&self.budgets);
        add(&mut budgets.live_words_emitted, emitted);
        add(&mut budgets.live_words_rewritten, rewritten);
    }

    /// A part's phrase (or not-heard) came, event `seq`, for a cut sent at `cut`: P3 waits for
    /// the committer's ack; a span of the part is kept when spans are on and the trace known.
    pub fn phrase_timed(&self, dictation: &str, (seq, part): (u64, u32), cut: Instant) {
        let mut timing = lock(&self.timing);
        if timing.saved.len() >= TIMINGS_MAX {
            timing.saved.clear();
        }
        let _before = timing.saved.insert((dictation.to_owned(), seq), cut);
        drop(timing);
        if !self.spans_on.load(Ordering::Relaxed) {
            return;
        }
        if let Some(hub) = self.traces.hub_span(dictation) {
            let span = PartSpan::new(&hub, (dictation, part), cut, SystemTime::now());
            let mut spans = lock(&self.spans);
            if spans.len() < SPANS_MAX {
                spans.push(span);
            }
        }
    }

    /// The committer acked a dictation's events up to `seq`: each phrase before it ends P3.
    pub fn acked(&self, dictation: &str, seq: u64) {
        let mut timing = lock(&self.timing);
        let range = (dictation.to_owned(), 0)..=(dictation.to_owned(), seq);
        let done: Vec<(String, u64)> = timing
            .saved
            .range(range)
            .map(|(key, _)| key.clone())
            .collect();
        let cuts: Vec<Instant> = done
            .iter()
            .filter_map(|key| timing.saved.remove(key))
            .collect();
        drop(timing);
        let mut budgets = lock(&self.budgets);
        for cut in cuts {
            budgets.part_end_to_saved.observe(millis(cut.elapsed()));
        }
    }

    /// Samples of a part never arrived (P6): counted, and an alert raised.
    pub fn missing(&self, dictation: &str, part: u32, samples: u64) {
        add(&mut lock(&self.budgets).samples_missing, samples);
        self.raise(Alert {
            budget: Budget::SamplesLost,
            value: samples,
            dictation: Some(dictation.to_owned()),
            part: Some(part),
        });
    }

    /// A withdrawn grant took this long to end its sessions (P14).
    pub fn consent_withdrawn(&self, took: Duration) {
        lock(&self.budgets).consent_to_stopped.observe(millis(took));
    }

    /// The committer's report of duplicates since its last (P7); one that passed raises an alert.
    pub fn duplicates(&self, refused: u64, passed: u64) {
        let mut budgets = lock(&self.budgets);
        add(&mut budgets.duplicates_refused, refused);
        add(&mut budgets.duplicates_passed, passed);
        drop(budgets);
        if passed > 0 {
            self.raise(Alert {
                budget: Budget::DuplicatesPassed,
                value: passed,
                dictation: None,
                part: None,
            });
        }
    }

    /// A device's report: false when it was already had (its `seq` not new).
    pub fn device_stats(&self, report: Report) -> bool {
        let stats = report.stats.clone();
        if !self.devices.take(report) {
            return false;
        }
        let mut budgets = lock(&self.budgets);
        add(&mut budgets.device_reports, 1);
        if let Some(ms) = stats.click_to_first_frame_ms {
            budgets.click_to_first_frame.observe(ms);
        }
        if let Some(ms) = stats.stop_to_drained_ms {
            budgets.stop_to_drained.observe(ms);
        }
        for ms in &stats.resumed_ms {
            budgets.back_to_resumed_browser.observe(*ms);
        }
        budgets.catch_up_permille = stats.catch_up_permille.or(budgets.catch_up_permille);
        add(&mut budgets.silent_samples, stats.silent_samples);
        add(&mut budgets.long_tasks, stats.long_tasks);
        add(&mut budgets.reconnects, stats.reconnects);
        for (why, count) in &stats.discarded {
            add(budgets.discarded.entry(why).or_default(), *count);
        }
        true
    }

    /// The budgets' families for the exposition.
    pub(crate) fn families(&self) -> Vec<Family> {
        let budgets = lock(&self.budgets).clone();
        families::families(
            &budgets,
            &self.devices.gauges(),
            self.site(),
            resident_bytes(),
        )
    }

    /// The part spans waiting for the OTLP export.
    pub fn take_spans(&self) -> Vec<PartSpan> {
        std::mem::take(&mut *lock(&self.spans))
    }

    /// The alerts for a committer's pull: only a pull of every tenant takes them.
    #[must_use]
    pub fn pull_alerts(&self, tenant: Option<&str>) -> Vec<Value> {
        if tenant.is_some() {
            return Vec::new();
        }
        let site = self.site();
        let budgets = self.alerts.take();
        let recognisers = self.alerts.take_recognisers();
        budgets
            .iter()
            .map(|alert| alert.to_json(site))
            .chain(recognisers.iter().map(|alert| alert.to_json(site)))
            .collect()
    }

    /// A recogniser is failing on its key (a log line of [`crate::Metrics::recogniser_failed`]
    /// was due): logs, counts and keeps an alert with the same reason and status.
    pub(crate) fn recogniser_failing(&self, due: &crate::metrics::failures::Due) {
        let alert = alert::RecogniserAlert {
            recogniser: due.recogniser.clone(),
            why: crate::metrics::failures::why_of(due.failure),
            status: due.failure.status(),
            count: due.count,
        };
        alert.log();
        add(
            lock(&self.budgets)
                .alerts
                .entry(alert::RECOGNISER_AUTH)
                .or_default(),
            1,
        );
        self.alerts.keep_recogniser(alert);
    }

    /// Logs, counts and keeps an alert.
    fn raise(&self, alert: Alert) {
        alert.log();
        add(
            lock(&self.budgets)
                .alerts
                .entry(alert.budget.name())
                .or_default(),
            1,
        );
        self.alerts.keep(alert);
    }
}

/// Whether a hello attaches a speaker again (a resume after the network came back).
#[must_use]
pub fn resumes_speaker(hello: &shruti_server::Hello) -> bool {
    matches!(
        hello,
        shruti_server::Hello::Attach {
            role: shruti_server::Role::Speaker,
            ..
        }
    )
}

/// A transport's session began: its dictation's trace is kept and a resumed speaker noted. The
/// trace is noted on the dictation in the hub too (`Hub::note`, which writes only when it
/// changed), so a restart keeps it.
pub fn greeted(
    served: &crate::Served,
    link: &crate::Link,
    trace: Option<TraceParent>,
    resumed: bool,
) {
    if let Some(session) = link.session() {
        let id = session.dictation();
        if let Some(trace) = &trace {
            let header = trace.header();
            let _kept_or_lost_with_a_restart =
                served
                    .hub
                    .note(id, crate::notes::TRACEPARENT, Some(&header));
        }
        served.metrics.nadi().greeted(id.as_str(), trace, resumed);
    }
}

/// Takes a device's report from a session: the speaker's is answered `taken` (`alreadyHad` when
/// its `seq` is not new); any other session's `notAllowed`, and nothing counts.
#[must_use]
pub fn take_stats(
    served: &crate::Served,
    link: &crate::Link,
    ask: u64,
    stats: stats::DeviceStats,
) -> shruti_server::ServerMessage {
    let Some(session) = link
        .session()
        .filter(|session| session.role() == shruti_server::Role::Speaker)
    else {
        return shruti_server::ServerMessage::NotAllowed { ask };
    };
    let dictation = session.dictation();
    let owner = served.hub.status(dictation).and_then(|status| status.owner);
    let report = Report {
        dictation: dictation.as_str().to_owned(),
        owner,
        stats,
    };
    let answer = if served.metrics.nadi().device_stats(report) {
        shruti_core::Answer::Taken
    } else {
        shruti_core::Answer::AlreadyHad
    };
    shruti_server::ServerMessage::Answer { ask, answer }
}

/// What a dictation's outgoing calls send as `traceparent`: the hub's span of its trace, looked
/// up at each call, so a trace that comes after the dictation was made still counts.
#[must_use]
pub fn trace_source(metrics: &Arc<crate::Metrics>, dictation: &str) -> TraceSource {
    let metrics = Arc::clone(metrics);
    let dictation = dictation.to_owned();
    Arc::new(move || metrics.nadi().traceparent(&dictation))
}

/// The process's resident memory in bytes, where the system tells it (`/proc/self/status`).
fn resident_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    kilobytes.checked_mul(1_024)
}

/// Whole milliseconds.
fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// Clears a map of timings that grew past its bound.
fn bounded<Key>(map: &mut HashMap<Key, Instant>) {
    if map.len() >= TIMINGS_MAX {
        map.clear();
    }
}

/// Locks a part of the telemetry. Every change under these locks is a few map or number calls.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn series(nadi: &Nadi) -> BTreeMap<String, u64> {
        nadi.families()
            .into_iter()
            .flat_map(|family| family.samples)
            .collect()
    }

    // covers: REQ-NADI-005
    #[test]
    fn the_hub_times_its_own_budgets() {
        let nadi = Nadi::new(None);
        nadi.expect_restart(["d-1"]);
        nadi.greeted("d-1", None, true);
        nadi.sound("d-1", 0, 0);
        nadi.sound("d-1", 0, 160);
        nadi.live_words("d-1", 0);
        nadi.live_words("d-1", 0);
        nadi.frame_handled(Duration::from_micros(80));
        nadi.churn(5, 2);
        nadi.phrase_timed("d-1", (7, 0), Instant::now());
        nadi.acked("d-1", 6);
        nadi.acked("d-1", 7);
        nadi.acked("d-1", 7);
        nadi.consent_withdrawn(Duration::from_millis(3));
        let got = series(&nadi);
        assert_eq!(
            got.get("shruti_speech_to_live_words_ms_count"),
            Some(&1),
            "the first only"
        );
        assert_eq!(
            got.get("shruti_part_end_to_saved_ms_count"),
            Some(&1),
            "acked once"
        );
        assert_eq!(
            got.get("shruti_back_to_resumed_ms_count{side=\"hub\"}"),
            Some(&1)
        );
        assert_eq!(got.get("shruti_restart_to_resumed_ms_count"), Some(&1));
        assert_eq!(
            got.get("shruti_frame_handling_us_bucket{le=\"100\"}"),
            Some(&1)
        );
        assert_eq!(got.get("shruti_live_words_rewritten_total"), Some(&2));
        assert_eq!(
            got.get("shruti_consent_withdrawn_to_stopped_ms_count"),
            Some(&1)
        );
        assert_eq!(
            got.get("shruti_alerts_total{budget=\"P13\"}"),
            None,
            "quick enough"
        );
    }

    // covers: REQ-NADI-004, REQ-NADI-006
    #[test]
    fn every_series_carries_the_site_and_broken_budgets_raise_alerts() {
        let nadi = Nadi::new(Some("north-1".to_owned()));
        nadi.missing("d-1", 3, 1_600);
        nadi.duplicates(4, 0);
        nadi.duplicates(0, 1);
        let got = series(&nadi);
        assert!(
            got.keys().all(|name| name.contains("site=\"north-1\"")),
            "{got:?}"
        );
        assert_eq!(
            got.get("shruti_samples_missing_total{site=\"north-1\"}"),
            Some(&1_600)
        );
        assert_eq!(
            got.get("shruti_duplicates_refused_total{site=\"north-1\"}"),
            Some(&4)
        );
        assert_eq!(
            got.get("shruti_alerts_total{site=\"north-1\",budget=\"P6\"}"),
            Some(&1)
        );
        assert!(
            nadi.pull_alerts(Some("tenant")).is_empty(),
            "only a pull of every tenant"
        );
        let alerts = nadi.pull_alerts(None);
        let budgets: Vec<&str> = alerts
            .iter()
            .filter_map(|alert| alert["budget"].as_str())
            .collect();
        assert_eq!(budgets, vec!["P6", "P7"]);
        assert_eq!(alerts[0]["dictationId"], "d-1");
        assert!(nadi.pull_alerts(None).is_empty(), "each once");
        assert!(
            got.keys().all(|name| !name.contains("d-1")),
            "no dictation in a label"
        );
    }

    // covers: REQ-NADI-003
    #[test]
    fn device_reports_move_the_numbers() {
        let nadi = Nadi::new(None);
        let stats = stats::DeviceStats {
            seq: 1,
            click_to_first_frame_ms: Some(180),
            resumed_ms: vec![900, 1_200],
            long_tasks: 3,
            long_task_max_ms: 120,
            heap_bytes: Some(41_000_000),
            catch_up_permille: Some(3_500),
            quota: "ok",
            discarded: BTreeMap::from([("silent", 2)]),
            ..stats::DeviceStats::default()
        };
        let report = |stats: stats::DeviceStats| Report {
            dictation: "d-1".to_owned(),
            owner: None,
            stats,
        };
        assert!(nadi.device_stats(report(stats.clone())));
        assert!(!nadi.device_stats(report(stats)), "had already");
        let got = series(&nadi);
        assert_eq!(
            got.get("shruti_click_to_first_frame_ms_bucket{le=\"200\"}"),
            Some(&1)
        );
        assert_eq!(
            got.get("shruti_back_to_resumed_ms_count{side=\"browser\"}"),
            Some(&2)
        );
        assert_eq!(got.get("shruti_device_long_tasks_total"), Some(&3));
        assert_eq!(got.get("shruti_device_heap_bytes_max"), Some(&41_000_000));
        assert_eq!(got.get("shruti_catch_up_permille"), Some(&3_500));
        assert_eq!(
            got.get("shruti_device_discarded_total{why=\"silent\"}"),
            Some(&2)
        );
        assert_eq!(got.get("shruti_device_quota{state=\"ok\"}"), Some(&1));
        assert_eq!(got.get("shruti_device_stats_total"), Some(&1));
    }

    /// Telemetry of a hub that started this long ago.
    fn started_ago(ago: Duration) -> Nadi {
        let started = Instant::now()
            .checked_sub(ago)
            .expect("the clock reaches back");
        Nadi {
            started,
            ..Nadi::new(None)
        }
    }

    // covers: REQ-NADI-012
    #[test]
    fn a_takeover_without_a_restart_times_no_restart() {
        let nadi = started_ago(Duration::from_secs(95));
        nadi.expect_restart([]);
        nadi.greeted("d-1", None, true);
        nadi.sound("d-1", 0, 0);
        nadi.greeted("d-1", None, true);
        nadi.sound("d-1", 0, 160);
        nadi.sound("d-1", 0, 320);
        let got = series(&nadi);
        assert_eq!(
            got.get("shruti_back_to_resumed_ms_count{side=\"hub\"}"),
            Some(&2),
            "P4 still timed"
        );
        assert_eq!(got.get("shruti_restart_to_resumed_ms_count"), Some(&0));
        assert_eq!(got.get("shruti_alerts_total{budget=\"P13\"}"), None);
        assert!(nadi.alerts.take().is_empty(), "no alert");
    }

    // covers: REQ-NADI-012
    #[test]
    fn a_dictation_begun_after_a_restart_never_times_it() {
        let nadi = started_ago(Duration::from_secs(95));
        nadi.expect_restart(["d-rebuilt"]);
        nadi.greeted("d-new", None, true);
        nadi.sound("d-new", 0, 0);
        let got = series(&nadi);
        assert_eq!(got.get("shruti_restart_to_resumed_ms_count"), Some(&0));
        assert_eq!(got.get("shruti_alerts_total{budget=\"P13\"}"), None);
    }

    // covers: REQ-NADI-005, REQ-NADI-006, REQ-NADI-012
    #[test]
    fn a_restart_times_each_rebuilt_dictation_once() {
        let nadi = started_ago(Duration::from_secs(6));
        nadi.expect_restart(["d-1"]);
        nadi.sound("d-1", 0, 0);
        assert_eq!(
            series(&nadi).get("shruti_restart_to_resumed_ms_count"),
            Some(&0),
            "not resumed yet"
        );
        nadi.greeted("d-1", None, true);
        nadi.sound("d-1", 0, 160);
        nadi.greeted("d-1", None, true);
        nadi.sound("d-1", 0, 320);
        let got = series(&nadi);
        assert_eq!(got.get("shruti_restart_to_resumed_ms_count"), Some(&1));
        assert_eq!(
            got.get("shruti_alerts_total{budget=\"P13\"}"),
            Some(&1),
            "above 5 s, once"
        );
    }
}
