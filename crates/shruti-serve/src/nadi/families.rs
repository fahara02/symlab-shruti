//! The budgets as Prometheus families, on the hub's one exposition (`GET /metrics`) and in the
//! in-process snapshot. Every series carries the host's `site` label when it set one; there is no
//! label per person or per dictation, so the number of series stays fixed.

use crate::exposition::{Family, bucket_samples, escape, series_name};

use super::budgets::{Buckets, Budgets};
use super::stats::DeviceGauges;

/// The labels of one series: the site first, then the others.
struct Labels<'a> {
    site: Option<&'a str>,
}

impl Labels<'_> {
    /// `site="…"` and `extra`, joined.
    fn with(&self, extra: &str) -> String {
        match (self.site, extra.is_empty()) {
            (None, _) => extra.to_owned(),
            (Some(site), true) => format!("site=\"{}\"", escape(site)),
            (Some(site), false) => format!("site=\"{}\",{extra}", escape(site)),
        }
    }
}

/// Every family of the budgets, in a fixed order.
pub(crate) fn families(
    budgets: &Budgets,
    devices: &DeviceGauges,
    site: Option<&str>,
    resident_bytes: Option<u64>,
) -> Vec<Family> {
    let labels = Labels { site };
    let mut list = histograms(budgets, &labels);
    list.extend(counters(budgets, &labels));
    list.extend(labelled_counters(budgets, &labels));
    list.extend(gauges(budgets, devices, &labels, resident_bytes));
    list
}

/// The histograms with only the site label: name, help and buckets.
fn plain_histograms(budgets: &Budgets) -> [(&'static str, &'static str, &Buckets); 7] {
    [
        (
            "shruti_click_to_first_frame_ms",
            "P1: ms from the click to the first frame journalled (devices).",
            &budgets.click_to_first_frame,
        ),
        (
            "shruti_stop_to_drained_ms",
            "Ms from a stop to every part sent and finished (devices).",
            &budgets.stop_to_drained,
        ),
        (
            "shruti_speech_to_live_words_ms",
            "P2: ms from a part's first sound to its first live words.",
            &budgets.speech_to_live_words,
        ),
        (
            "shruti_part_end_to_saved_ms",
            "P3: ms from a part's cut to the committer's ack of its record line.",
            &budgets.part_end_to_saved,
        ),
        (
            "shruti_frame_handling_us",
            "P12: microseconds the hub took to handle one sound frame.",
            &budgets.frame_handling,
        ),
        (
            "shruti_restart_to_resumed_ms",
            "P13: ms from the start after a restart to the first resumed frame.",
            &budgets.restart_to_resumed,
        ),
        (
            "shruti_consent_withdrawn_to_stopped_ms",
            "P14: ms from a withdrawn grant to its sessions ended.",
            &budgets.consent_to_stopped,
        ),
    ]
}

/// The histograms.
fn histograms(budgets: &Budgets, labels: &Labels<'_>) -> Vec<Family> {
    let mut list: Vec<Family> = plain_histograms(budgets)
        .into_iter()
        .map(|(name, help, buckets)| Family {
            name,
            help,
            kind: "histogram",
            samples: bucket_series(name, &labels.with(""), buckets),
        })
        .collect();
    let name = "shruti_back_to_resumed_ms";
    let browser = labels.with("side=\"browser\"");
    let mut resumed = bucket_series(name, &browser, &budgets.back_to_resumed_browser);
    let hub = labels.with("side=\"hub\"");
    resumed.extend(bucket_series(name, &hub, &budgets.back_to_resumed_hub));
    list.push(Family {
        name,
        help: "P4: ms from the network back to sound resumed, by side.",
        kind: "histogram",
        samples: resumed,
    });
    list
}

/// The counters without labels of their own.
fn counters(budgets: &Budgets, labels: &Labels<'_>) -> Vec<Family> {
    let mut list = budget_counters(budgets).to_vec();
    list.extend(device_counters(budgets));
    list.into_iter()
        .map(|(name, help, value)| Family {
            name,
            help,
            kind: "counter",
            samples: vec![(series_name(name, &labels.with("")), value)],
        })
        .collect()
}

/// A counter: name, help and value.
type Counter = (&'static str, &'static str, u64);

/// The counters of the budgets.
fn budget_counters(budgets: &Budgets) -> [Counter; 6] {
    [
        (
            "shruti_samples_missing_total",
            "P6: samples that never arrived (missing parts and gaps); must stay 0.",
            budgets.samples_missing,
        ),
        (
            "shruti_duplicates_refused_total",
            "P7: duplicate record lines the committer refused, as it reports.",
            budgets.duplicates_refused,
        ),
        (
            "shruti_duplicates_passed_total",
            "P7: duplicate record lines that got through the committer; must stay 0.",
            budgets.duplicates_passed,
        ),
        (
            "shruti_device_long_tasks_total",
            "P8: page tasks over 50 ms, as devices report.",
            budgets.long_tasks,
        ),
        (
            "shruti_live_words_emitted_total",
            "P17: live words shown.",
            budgets.live_words_emitted,
        ),
        (
            "shruti_live_words_rewritten_total",
            "P17: live words already shown that changed.",
            budgets.live_words_rewritten,
        ),
    ]
}

/// The counters of what devices report.
fn device_counters(budgets: &Budgets) -> [Counter; 3] {
    [
        (
            "shruti_device_stats_total",
            "Device stats reports taken.",
            budgets.device_reports,
        ),
        (
            "shruti_device_silent_samples_total",
            "Samples devices judged silent and did not send.",
            budgets.silent_samples,
        ),
        (
            "shruti_device_reconnects_total",
            "Reconnects devices report.",
            budgets.reconnects,
        ),
    ]
}

/// The counters with a label.
fn labelled_counters(budgets: &Budgets, labels: &Labels<'_>) -> Vec<Family> {
    let by = |name: &'static str,
              label: &str,
              values: &std::collections::BTreeMap<&'static str, u64>| {
        values
            .iter()
            .map(|(key, value)| {
                let extra = format!("{label}=\"{}\"", escape(key));
                (series_name(name, &labels.with(&extra)), *value)
            })
            .collect()
    };
    vec![
        Family {
            name: "shruti_device_discarded_total",
            help: "Parts devices discarded, by why (silent, short).",
            kind: "counter",
            samples: by("shruti_device_discarded_total", "why", &budgets.discarded),
        },
        Family {
            name: "shruti_alerts_total",
            help: "Alerts raised, by budget (P6, P7, P13, recogniserAuth).",
            kind: "counter",
            samples: by("shruti_alerts_total", "budget", &budgets.alerts),
        },
    ]
}

/// A gauge without labels of its own: name, help and value, if known.
type Gauge = (&'static str, &'static str, Option<u64>);

/// The gauges: devices heard from lately, the last catch-up and the hub's memory.
fn gauges(
    budgets: &Budgets,
    devices: &DeviceGauges,
    labels: &Labels<'_>,
    resident_bytes: Option<u64>,
) -> Vec<Family> {
    let quota = devices
        .quota
        .iter()
        .map(|(state, count)| {
            let extra = format!("state=\"{}\"", escape(state));
            let name = series_name("shruti_device_quota", &labels.with(&extra));
            (name, *count)
        })
        .collect();
    let mut list: Vec<Family> = device_gauges(devices)
        .into_iter()
        .chain(hub_gauges(budgets, resident_bytes))
        .map(|(name, help, value)| Family {
            name,
            help,
            kind: "gauge",
            samples: value
                .map(|value| (series_name(name, &labels.with("")), value))
                .into_iter()
                .collect(),
        })
        .collect();
    list.push(Family {
        name: "shruti_device_quota",
        help: "Devices heard from lately, by the state of their room for kept sound.",
        kind: "gauge",
        samples: quota,
    });
    list
}

/// What devices heard from lately report.
fn device_gauges(devices: &DeviceGauges) -> [Gauge; 5] {
    [
        (
            "shruti_device_kept_parts",
            "Parts kept on devices heard from lately, summed.",
            Some(devices.kept_parts),
        ),
        (
            "shruti_device_kept_bytes",
            "Bytes kept on devices heard from lately, summed.",
            Some(devices.kept_bytes),
        ),
        (
            "shruti_device_long_task_max_ms",
            "P8: the longest page task devices heard from lately report.",
            Some(devices.long_task_max_ms),
        ),
        (
            "shruti_device_heap_bytes_max",
            "P10: the largest page heap devices heard from lately report.",
            devices.heap_bytes_max,
        ),
        (
            "shruti_device_capture_cpu_permille_max",
            "The highest capture CPU share devices report, in thousandths.",
            devices.capture_cpu_permille_max,
        ),
    ]
}

/// The last catch-up and the hub's own memory.
fn hub_gauges(budgets: &Budgets, resident_bytes: Option<u64>) -> [Gauge; 2] {
    [
        (
            "shruti_catch_up_permille",
            "P5: the last catch-up speed reported, in thousandths of real time.",
            budgets.catch_up_permille,
        ),
        (
            "shruti_resident_bytes",
            "P10: the hub's resident memory in bytes (where the system tells it).",
            resident_bytes,
        ),
    ]
}

/// The series of one histogram with these labels.
fn bucket_series(name: &str, labels: &str, buckets: &Buckets) -> Vec<(String, u64)> {
    bucket_samples(
        name,
        labels,
        (buckets.cumulative(), buckets.sum, buckets.count),
    )
}
