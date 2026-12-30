//! A browser's `stats` message: what the device measured, sent over the dictation's own session
//! (not a new endpoint) every 30 s and at stop, by the speaker:
//!
//! ```json
//! { "kind": "command", "ask": 9, "command": { "kind": "stats", "seq": 3, "final": false,
//!   "clickToFirstFrameMs": 180, "keptParts": 2, "keptBytes": 64000, "quota": "ok",
//!   "silentSamples": 32000, "discarded": { "silent": 2, "short": 1 }, "longTasks": 3,
//!   "longTaskMaxMs": 120, "heapBytes": 41000000, "reconnects": 1, "resumedMs": [850],
//!   "catchUpPermille": 3500 } }
//! ```
//!
//! Every field but `kind` and `seq` may be left out. Counts (`silentSamples`, `discarded`,
//! `longTasks`, `reconnects`, `resumedMs`) are what happened since the report before; `kept…`,
//! `quota`, `heapBytes`, `captureCpuPermille` and `catchUpPermille` are the state now. `seq`
//! numbers the dictation's reports: one at or below a report already taken is answered
//! `alreadyHad` and counts nothing, so a report sent again counts once. The hub answers it
//! itself (`notAllowed` for a session that is not the speaker); the engine never sees it. Nothing
//! in it is text, sound, a name or a person's id.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use shruti_json::reader::JsonProblem;

/// The states of a device's room for kept sound.
pub const QUOTA_STATES: [&str; 4] = ["ok", "quotaLow", "quotaFull", "unknown"];
/// Why a device discarded a part.
pub const DISCARD_WHYS: [&str; 2] = ["silent", "short"];
/// The most `resumedMs` one report holds.
pub const RESUMED_MAX: usize = 16;
/// The largest number a report may give: JavaScript's largest safe whole number.
const NUMBER_MAX: u64 = 9_007_199_254_740_991;
/// The most reports kept for the committer; past it the oldest go.
const REPORTS_MAX: usize = 10_000;
/// The most dictations whose last report is remembered.
const DEVICES_MAX: usize = 65_536;
/// A device counts in the gauges while its last report is younger than this (three reports).
pub const LATELY: Duration = Duration::from_secs(90);

/// One report of a device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceStats {
    /// The report's number within its dictation.
    pub seq: u64,
    /// The last report, sent at stop.
    pub last: bool,
    /// P1: click to first frame journalled, once per capture.
    pub click_to_first_frame_ms: Option<u64>,
    /// Stop to every part sent and finished.
    pub stop_to_drained_ms: Option<u64>,
    /// Parts kept on the device now.
    pub kept_parts: u64,
    /// Bytes kept on the device now.
    pub kept_bytes: u64,
    /// The state of its room (one of [`QUOTA_STATES`]).
    pub quota: &'static str,
    /// Samples judged silent and not sent, since the report before.
    pub silent_samples: u64,
    /// Parts discarded since the report before, by why.
    pub discarded: BTreeMap<&'static str, u64>,
    /// Page tasks over 50 ms since the report before.
    pub long_tasks: u64,
    /// The longest of them.
    pub long_task_max_ms: u64,
    /// Capture CPU share now, in thousandths, where measurable.
    pub capture_cpu_permille: Option<u64>,
    /// The page's JavaScript heap now, where measurable.
    pub heap_bytes: Option<u64>,
    /// Reconnects since the report before.
    pub reconnects: u64,
    /// P4: network back to resumed, each since the report before.
    pub resumed_ms: Vec<u64>,
    /// P5: the last catch-up's speed, in thousandths of real time.
    pub catch_up_permille: Option<u64>,
}

/// Reads a client's text message as a `stats` command: `None` when it is not one, else its
/// `ask` and report, or where it does not fit.
#[must_use]
pub fn read(text: &str) -> Option<Result<(u64, DeviceStats), JsonProblem>> {
    if !text.contains("\"stats\"") {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    let message = value.as_object()?;
    let command = message.get("command")?.as_object()?;
    if message.get("kind")?.as_str()? != "command" || command.get("kind")?.as_str()? != "stats" {
        return None;
    }
    Some(read_command(message, command))
}

/// The keys a `stats` command may hold.
const KEYS: [&str; 17] = [
    "kind",
    "seq",
    "final",
    "clickToFirstFrameMs",
    "stopToDrainedMs",
    "keptParts",
    "keptBytes",
    "quota",
    "silentSamples",
    "discarded",
    "longTasks",
    "longTaskMaxMs",
    "captureCpuPermille",
    "heapBytes",
    "reconnects",
    "resumedMs",
    "catchUpPermille",
];

/// The `ask` and the report of a `stats` command.
fn read_command(
    message: &Map<String, Value>,
    command: &Map<String, Value>,
) -> Result<(u64, DeviceStats), JsonProblem> {
    only(message, &["kind", "ask", "command"], "message")?;
    let ask = message
        .get("ask")
        .and_then(Value::as_u64)
        .ok_or_else(|| JsonProblem::new("message.ask", "expected a whole number"))?;
    only(command, &KEYS, "message.command")?;
    let number = |key: &str| optional(command, key);
    let stats = DeviceStats {
        seq: number("seq")?.ok_or_else(|| problem("seq", "expected a whole number"))?,
        last: flag(command)?,
        click_to_first_frame_ms: number("clickToFirstFrameMs")?,
        stop_to_drained_ms: number("stopToDrainedMs")?,
        kept_parts: number("keptParts")?.unwrap_or(0),
        kept_bytes: number("keptBytes")?.unwrap_or(0),
        quota: quota(command)?,
        silent_samples: number("silentSamples")?.unwrap_or(0),
        discarded: discarded(command)?,
        long_tasks: number("longTasks")?.unwrap_or(0),
        long_task_max_ms: number("longTaskMaxMs")?.unwrap_or(0),
        capture_cpu_permille: number("captureCpuPermille")?,
        heap_bytes: number("heapBytes")?,
        reconnects: number("reconnects")?.unwrap_or(0),
        resumed_ms: resumed(command)?,
        catch_up_permille: number("catchUpPermille")?,
    };
    Ok((ask, stats))
}

/// A problem at a key of the command.
fn problem(key: &str, what: &str) -> JsonProblem {
    JsonProblem::new(&format!("message.command.{key}"), what)
}

/// An object with only these keys; another is named.
fn only(object: &Map<String, Value>, known: &[&str], path: &str) -> Result<(), JsonProblem> {
    match object.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(JsonProblem::new(&format!("{path}.{key}"), "unknown key")),
        None => Ok(()),
    }
}

/// A whole number of the command, `None` when absent or null.
fn optional(command: &Map<String, Value>, key: &str) -> Result<Option<u64>, JsonProblem> {
    match command.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|number| *number <= NUMBER_MAX)
            .map(Some)
            .ok_or_else(|| problem(key, "expected a whole number")),
    }
}

/// `final`, false when absent.
fn flag(command: &Map<String, Value>) -> Result<bool, JsonProblem> {
    match command.get("final") {
        None | Some(Value::Null) => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| problem("final", "expected true or false")),
    }
}

/// `quota`, `unknown` when absent.
fn quota(command: &Map<String, Value>) -> Result<&'static str, JsonProblem> {
    match command.get("quota") {
        None | Some(Value::Null) => Ok("unknown"),
        Some(value) => value
            .as_str()
            .and_then(|state| QUOTA_STATES.into_iter().find(|known| *known == state))
            .ok_or_else(|| problem("quota", "expected ok, quotaLow, quotaFull or unknown")),
    }
}

/// `discarded`: counts by why.
fn discarded(command: &Map<String, Value>) -> Result<BTreeMap<&'static str, u64>, JsonProblem> {
    let mut counts = BTreeMap::new();
    let Some(value) = command.get("discarded").filter(|value| !value.is_null()) else {
        return Ok(counts);
    };
    let object = value
        .as_object()
        .ok_or_else(|| problem("discarded", "expected an object of counts by why"))?;
    for (why, count) in object {
        let known = DISCARD_WHYS
            .into_iter()
            .find(|known| *known == why.as_str());
        let count = count.as_u64().filter(|number| *number <= NUMBER_MAX);
        match known.zip(count) {
            Some((why, count)) => {
                let _none = counts.insert(why, count);
            }
            None => {
                return Err(problem(
                    &format!("discarded.{why}"),
                    "expected a whole number",
                ));
            }
        }
    }
    Ok(counts)
}

/// `resumedMs`: at most [`RESUMED_MAX`] whole numbers.
fn resumed(command: &Map<String, Value>) -> Result<Vec<u64>, JsonProblem> {
    let Some(value) = command.get("resumedMs").filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    let wrong = || problem("resumedMs", "expected at most 16 whole numbers");
    let list = value
        .as_array()
        .filter(|list| list.len() <= RESUMED_MAX)
        .ok_or_else(wrong)?;
    list.iter()
        .map(|item| {
            item.as_u64()
                .filter(|number| *number <= NUMBER_MAX)
                .ok_or_else(wrong)
        })
        .collect()
}

/// What the devices heard from lately add up to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceGauges {
    /// Parts kept, summed.
    pub kept_parts: u64,
    /// Bytes kept, summed.
    pub kept_bytes: u64,
    /// Devices by the state of their room.
    pub quota: BTreeMap<&'static str, u64>,
    /// The longest page task reported.
    pub long_task_max_ms: u64,
    /// The largest heap reported.
    pub heap_bytes_max: Option<u64>,
    /// The highest capture CPU share reported.
    pub capture_cpu_permille_max: Option<u64>,
}

/// A report kept for the committer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The dictation.
    pub dictation: String,
    /// Its owner when the report came, if known.
    pub owner: Option<String>,
    /// The report.
    pub stats: DeviceStats,
}

/// The devices' last reports, by dictation, and the reports not pulled yet.
#[derive(Debug, Default)]
pub struct Devices {
    last: Mutex<HashMap<String, (Instant, DeviceStats)>>,
    reports: Mutex<VecDeque<Report>>,
}

impl Devices {
    /// Takes a report: false when one with the same or a later `seq` was taken for the dictation.
    pub fn take(&self, report: Report) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last
            .get(&report.dictation)
            .is_some_and(|(_at, before)| before.seq >= report.stats.seq)
        {
            return false;
        }
        if last.len() >= DEVICES_MAX {
            last.retain(|_dictation, (at, _stats)| at.elapsed() < LATELY);
        }
        let _before = last.insert(
            report.dictation.clone(),
            (Instant::now(), report.stats.clone()),
        );
        drop(last);
        let mut reports = self.reports.lock().unwrap_or_else(PoisonError::into_inner);
        if reports.len() >= REPORTS_MAX {
            let _oldest = reports.pop_front();
        }
        reports.push_back(report);
        true
    }

    /// Takes the reports `wanted` picks, in the order they came; the others stay.
    pub fn pull(&self, wanted: impl Fn(&Report) -> bool) -> Vec<Report> {
        let mut kept = self.reports.lock().unwrap_or_else(PoisonError::into_inner);
        let (taken, left): (VecDeque<Report>, VecDeque<Report>) = kept.drain(..).partition(&wanted);
        *kept = left;
        taken.into()
    }

    /// The gauges over the devices heard from within [`LATELY`] whose last report was not final.
    #[must_use]
    pub fn gauges(&self) -> DeviceGauges {
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let mut gauges = DeviceGauges::default();
        let lately = last
            .values()
            .filter(|(at, stats)| at.elapsed() < LATELY && !stats.last);
        for (_at, stats) in lately {
            gauges.kept_parts = gauges.kept_parts.saturating_add(stats.kept_parts);
            gauges.kept_bytes = gauges.kept_bytes.saturating_add(stats.kept_bytes);
            let devices = gauges.quota.entry(stats.quota).or_default();
            *devices = devices.saturating_add(1);
            gauges.long_task_max_ms = gauges.long_task_max_ms.max(stats.long_task_max_ms);
            gauges.heap_bytes_max = gauges.heap_bytes_max.max(stats.heap_bytes);
            gauges.capture_cpu_permille_max = gauges
                .capture_cpu_permille_max
                .max(stats.capture_cpu_permille);
        }
        gauges
    }
}

/// A report as the committer's pull gives it (`kind: "deviceStats"`).
#[must_use]
pub fn pull_json(stats: &DeviceStats) -> Value {
    json!({
        "seq": stats.seq, "final": stats.last,
        "clickToFirstFrameMs": stats.click_to_first_frame_ms,
        "stopToDrainedMs": stats.stop_to_drained_ms,
        "keptParts": stats.kept_parts, "keptBytes": stats.kept_bytes, "quota": stats.quota,
        "silentSamples": stats.silent_samples, "discarded": stats.discarded,
        "longTasks": stats.long_tasks, "longTaskMaxMs": stats.long_task_max_ms,
        "captureCpuPermille": stats.capture_cpu_permille, "heapBytes": stats.heap_bytes,
        "reconnects": stats.reconnects, "resumedMs": stats.resumed_ms,
        "catchUpPermille": stats.catch_up_permille,
    })
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn message(command: Value) -> String {
        json!({ "kind": "command", "ask": 9, "command": command }).to_string()
    }

    fn named(command: Value) -> Option<String> {
        read(&message(command))
            .and_then(Result::err)
            .map(|problem| problem.path)
    }

    // covers: REQ-NADI-002
    #[test]
    fn a_stats_report_is_read_and_a_bad_one_is_named() {
        let full = json!({ "kind": "stats", "seq": 3, "final": true, "clickToFirstFrameMs": 180,
            "keptParts": 2, "keptBytes": 64_000, "quota": "quotaLow", "silentSamples": 32_000,
            "discarded": { "silent": 2, "short": 1 }, "longTasks": 3, "longTaskMaxMs": 120,
            "heapBytes": 41_000_000, "reconnects": 1, "resumedMs": [850],
            "catchUpPermille": 3_500 });
        let (ask, stats) = read(&message(full)).unwrap().unwrap();
        assert_eq!(ask, 9);
        assert_eq!((stats.seq, stats.last, stats.quota), (3, true, "quotaLow"));
        assert_eq!(stats.discarded.get("short"), Some(&1));
        assert_eq!(stats.resumed_ms, vec![850]);
        assert_eq!(stats.capture_cpu_permille, None);
        let bare = read(&message(json!({ "kind": "stats", "seq": 0 })))
            .unwrap()
            .unwrap()
            .1;
        assert_eq!(bare.quota, "unknown");
        let cut = message(json!({ "kind": "cut", "part": 0 }));
        assert!(read(&cut).is_none(), "another command is not this one");
        let path = |text: &str| Some(text.to_owned());
        assert_eq!(
            named(json!({ "kind": "stats" })),
            path("message.command.seq")
        );
        assert_eq!(
            named(json!({ "kind": "stats", "seq": 1, "text": "x" })),
            path("message.command.text")
        );
        assert_eq!(
            named(json!({ "kind": "stats", "seq": 1, "quota": "full" })),
            path("message.command.quota")
        );
        assert_eq!(
            named(json!({ "kind": "stats", "seq": 1, "discarded": { "loud": 1 } })),
            path("message.command.discarded.loud")
        );
        assert_eq!(
            named(json!({ "kind": "stats", "seq": 1, "resumedMs": vec![1; 17] })),
            path("message.command.resumedMs")
        );
        assert_eq!(
            named(json!({ "kind": "stats", "seq": -1 })),
            path("message.command.seq")
        );
    }

    // covers: REQ-NADI-002, REQ-NADI-003
    #[test]
    fn a_report_counts_once_and_the_committer_pulls_each_once() {
        let devices = Devices::default();
        let report = |seq: u64, kept_bytes: u64| Report {
            dictation: "d-1".to_owned(),
            owner: None,
            stats: DeviceStats {
                seq,
                kept_bytes,
                quota: "ok",
                ..DeviceStats::default()
            },
        };
        assert!(devices.take(report(1, 100)));
        assert!(!devices.take(report(1, 100)), "the same seq again");
        assert!(!devices.take(report(0, 100)), "an earlier seq");
        assert!(devices.take(report(2, 300)));
        let gauges = devices.gauges();
        assert_eq!(
            gauges.kept_bytes, 300,
            "the last report counts, not a sum of reports"
        );
        assert_eq!(gauges.quota.get("ok"), Some(&1));
        assert_eq!(devices.pull(|_report| true).len(), 2);
        assert!(devices.pull(|_report| true).is_empty(), "each once");
        let pulled = pull_json(&report(2, 300).stats);
        assert_eq!(pulled["keptBytes"], 300);
    }
}
