//! The monitoring numbers as series: the Prometheus text format (`GET /metrics`) and an
//! in-process snapshot, both from the same list so they cannot differ. Label values are names of
//! roles, kinds, faults and recognisers from the settings; never text a person said.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use shruti_server::Hub;

use crate::histogram::Histogram;
use crate::metrics::{Counts, Metrics};

/// One metric: its name, help and type, and every series of it as `(name{labels}, value)`.
pub(crate) struct Family {
    pub(crate) name: &'static str,
    pub(crate) help: &'static str,
    pub(crate) kind: &'static str,
    pub(crate) samples: Vec<(String, u64)>,
}

/// The numbers at one moment: each series by its name with labels, such as
/// `shruti_phrases_total` or `shruti_events_total{kind="phrase"}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetricsSnapshot {
    /// Every series and its value; histograms as their `_bucket`, `_sum` and `_count` series; a
    /// `_seconds` series in milliseconds.
    pub series: BTreeMap<String, u64>,
}

impl MetricsSnapshot {
    /// A series' value; 0 when it has not been counted.
    #[must_use]
    pub fn get(&self, series: &str) -> u64 {
        self.series.get(series).copied().unwrap_or(0)
    }
}

impl Metrics {
    /// The numbers now, with the hub's own when given.
    #[must_use]
    pub fn snapshot(&self, hub: Option<&Hub>) -> MetricsSnapshot {
        let series = families(self, hub)
            .into_iter()
            .flat_map(|family| family.samples)
            .collect();
        MetricsSnapshot { series }
    }

    /// The numbers now in the Prometheus text format.
    #[must_use]
    pub fn render(&self, hub: Option<&Hub>) -> String {
        let mut text = String::new();
        for family in families(self, hub) {
            let _help = writeln!(text, "# HELP {} {}", family.name, family.help);
            let _kind = writeln!(text, "# TYPE {} {}", family.name, family.kind);
            let seconds = family.name.ends_with("_seconds");
            for (series, value) in &family.samples {
                let _sample = if seconds {
                    writeln!(text, "{series} {}", seconds_of(*value))
                } else {
                    writeln!(text, "{series} {value}")
                };
            }
        }
        text
    }
}

/// Milliseconds as seconds with three decimals: a `_seconds` series is kept in milliseconds.
fn seconds_of(ms: u64) -> String {
    let whole = ms.checked_div(1_000).unwrap_or(0);
    let rest = ms.checked_rem(1_000).unwrap_or(0);
    format!("{whole}.{rest:03}")
}

/// A series' full name.
pub(crate) fn series_name(name: &str, labels: &str) -> String {
    if labels.is_empty() {
        name.to_owned()
    } else {
        format!("{name}{{{labels}}}")
    }
}

/// Every family, in a fixed order.
pub(crate) fn families(metrics: &Metrics, hub: Option<&Hub>) -> Vec<Family> {
    let counts = metrics.counts();
    let mut list = Vec::new();
    if let Some(hub) = hub {
        let open = u64::try_from(hub.dictations()).unwrap_or(u64::MAX);
        list.push(one(
            "shruti_dictations_open",
            "Dictations held now.",
            "gauge",
            open,
        ));
    }
    list.extend(session_families(&counts));
    list.extend(step_families(&counts));
    list.extend(other_families(&counts));
    list.extend(stream_families(&counts));
    list.extend(recogniser_families(&counts));
    list.push(sound_sent_family(&counts));
    list.extend(placement_families(&counts));
    list.extend(latency_families(&counts));
    list.extend(phase_families(metrics.phases()));
    drop(counts);
    list.extend(metrics.nadi().families());
    list
}

/// Draining now, the last drain's time and the time to ready; a time not measured yet has no
/// series. Kept in milliseconds, written in seconds.
fn phase_families(phases: crate::drain::Phases) -> Vec<Family> {
    let timed = |name, help, ms: Option<u64>| Family {
        name,
        help,
        kind: "gauge",
        samples: ms.map(|ms| (name.to_owned(), ms)).into_iter().collect(),
    };
    vec![
        one(
            "shruti_draining",
            "1 while the server drains before a stop, 0 otherwise.",
            "gauge",
            u64::from(phases.draining),
        ),
        timed(
            "shruti_drain_seconds",
            "Seconds the last drain took, from its start to the end of the server.",
            phases.drain_ms,
        ),
        timed(
            "shruti_ready_seconds",
            "Seconds from the server's start to ready: journals rebuilt, listening, models loaded.",
            phases.ready_ms,
        ),
    ]
}

/// Sessions by role, and those closed as too slow.
fn session_families(counts: &Counts) -> Vec<Family> {
    vec![
        labelled(
            "shruti_sessions",
            "Sessions attached now, by role.",
            "gauge",
            ("role", &counts.sessions),
        ),
        labelled(
            "shruti_sessions_too_slow_total",
            "Sessions closed because the client did not read fast enough, by role.",
            "counter",
            ("role", &counts.too_slow),
        ),
    ]
}

/// Steps, events, phrases, parts not heard.
fn step_families(counts: &Counts) -> Vec<Family> {
    vec![
        one(
            "shruti_steps_total",
            "Steps of every dictation.",
            "counter",
            counts.steps,
        ),
        labelled(
            "shruti_events_total",
            "Events, by kind.",
            "counter",
            ("kind", &counts.events),
        ),
        one(
            "shruti_phrases_total",
            "Phrases written.",
            "counter",
            counts.phrases,
        ),
        labelled(
            "shruti_parts_not_heard_total",
            "Parts that could not be heard, by reason.",
            "counter",
            ("reason", &counts.not_heard),
        ),
    ]
}

/// Questions, journal, live words.
fn other_families(counts: &Counts) -> Vec<Family> {
    let questions = "shruti_questions_answered_total";
    vec![
        one(
            "shruti_questions_asked_total",
            "Questions asked.",
            "counter",
            counts.questions_asked,
        ),
        one(
            questions,
            "Questions answered.",
            "counter",
            counts.questions_answered,
        ),
        one(
            "shruti_journal_appends_total",
            "Journal records written.",
            "counter",
            counts.journal_appends,
        ),
        one(
            "shruti_journal_failures_total",
            "Journal writes that failed.",
            "counter",
            counts.journal_failures,
        ),
        one(
            "shruti_live_updates_total",
            "Live words shown.",
            "counter",
            counts.live_updates,
        ),
        one(
            "shruti_live_flicker_total",
            "Times live words already shown changed.",
            "counter",
            counts.live_flicker,
        ),
    ]
}

/// The streamed live pass: streams opened and failed, sound dropped from it.
fn stream_families(counts: &Counts) -> Vec<Family> {
    vec![
        one(
            "shruti_live_streams_opened_total",
            "Streams of the live pass opened.",
            "counter",
            counts.live_streams_opened,
        ),
        one(
            "shruti_live_stream_failures_total",
            "Streams of the live pass that failed or could not be opened.",
            "counter",
            counts.live_stream_failures,
        ),
        one(
            "shruti_live_dropped_ms_total",
            "Sound dropped from the live pass (a stream behind or not open), in milliseconds.",
            "counter",
            counts.live_dropped_ms,
        ),
    ]
}

/// Hearings and faults by recogniser.
fn recogniser_families(counts: &Counts) -> Vec<Family> {
    let hearings = counts
        .hearings
        .iter()
        .map(|((recogniser, outcome), value)| {
            let labels = format!(
                "recogniser=\"{}\",outcome=\"{outcome}\"",
                escape(recogniser)
            );
            (series_name("shruti_hearings_total", &labels), *value)
        });
    let faults = counts
        .recogniser_faults
        .iter()
        .map(|((recogniser, kind, why), value)| {
            let labels = format!(
                "recogniser=\"{}\",kind=\"{kind}\",why=\"{}\"",
                escape(recogniser),
                escape(why)
            );
            (
                series_name("shruti_recogniser_faults_total", &labels),
                *value,
            )
        });
    vec![
        Family {
            name: "shruti_hearings_total",
            help: "Hearings by recogniser and outcome (answered or the failure).",
            kind: "counter",
            samples: hearings.collect(),
        },
        Family {
            name: "shruti_recogniser_faults_total",
            help: "Faults the engine met with a recogniser's hearing, by recogniser, kind and why.",
            kind: "counter",
            samples: faults.collect(),
        },
        failure_family(counts),
    ]
}

/// Every failure of a recogniser (a router's members included), by reason and HTTP status.
fn failure_family(counts: &Counts) -> Family {
    let failures = counts
        .recogniser_failures
        .iter()
        .map(|((recogniser, why, status), value)| {
            let status = status.map_or_else(String::new, |status| format!(",status=\"{status}\""));
            let labels = format!(
                "recogniser=\"{}\",why=\"{why}\"{status}",
                escape(recogniser)
            );
            (
                series_name("shruti_recogniser_failures_total", &labels),
                *value,
            )
        });
    Family {
        name: "shruti_recogniser_failures_total",
        help: "Recognisers' failures (a router's members included), by reason and HTTP status.",
        kind: "counter",
        samples: failures.collect(),
    }
}

/// Placements taken and refused, words left not placed.
fn placement_families(counts: &Counts) -> Vec<Family> {
    let refused: BTreeMap<&str, u64> = counts
        .placements_refused
        .iter()
        .map(|(why, value)| (why.as_str(), *value))
        .collect();
    let left: BTreeMap<&str, u64> = counts
        .left_not_placed
        .iter()
        .map(|(why, value)| (why.as_str(), *value))
        .collect();
    vec![
        one(
            "shruti_placements_taken_total",
            "Placements taken.",
            "counter",
            counts.placements_taken,
        ),
        labelled(
            "shruti_placements_refused_total",
            "Placements refused, by fault.",
            "counter",
            ("why", &refused),
        ),
        labelled(
            "shruti_left_not_placed_total",
            "Times the engine left words not placed, by the last fault.",
            "counter",
            ("why", &left),
        ),
        one(
            "shruti_words_not_placed_total",
            "Words no item held.",
            "counter",
            counts.words_not_placed,
        ),
    ]
}

/// The latency histograms.
fn latency_families(counts: &Counts) -> Vec<Family> {
    let name = "shruti_hearing_ms";
    let samples = counts
        .hearing
        .iter()
        .flat_map(|(recogniser, hearing)| {
            let label = format!("recogniser=\"{}\"", escape(recogniser));
            histogram_samples(name, &label, hearing)
        })
        .collect();
    vec![
        Family {
            name: "shruti_cut_to_phrase_ms",
            help: "Milliseconds from a cut to its phrase or not-heard.",
            kind: "histogram",
            samples: histogram_samples("shruti_cut_to_phrase_ms", "", &counts.cut_to_phrase),
        },
        Family {
            name,
            help: "Milliseconds from a hearing wish to its answer, by recogniser.",
            kind: "histogram",
            samples,
        },
    ]
}

/// The `_bucket`, `_sum` and `_count` series of one histogram.
fn histogram_samples(name: &str, label: &str, histogram: &Histogram) -> Vec<(String, u64)> {
    let cumulative = histogram.cumulative();
    bucket_samples(name, label, (cumulative, histogram.sum_ms, histogram.count))
}

/// The `_bucket`, `_sum` and `_count` series of cumulative buckets, their sum and count.
pub(crate) fn bucket_samples(
    name: &str,
    label: &str,
    (cumulative, sum, count): (Vec<(String, u64)>, u64, u64),
) -> Vec<(String, u64)> {
    let with = |extra: &str| match (label.is_empty(), extra.is_empty()) {
        (true, _) => extra.to_owned(),
        (false, true) => label.to_owned(),
        (false, false) => format!("{label},{extra}"),
    };
    let mut samples: Vec<(String, u64)> = cumulative
        .into_iter()
        .map(|(le, value)| {
            let labels = with(&format!("le=\"{le}\""));
            (series_name(&format!("{name}_bucket"), &labels), value)
        })
        .collect();
    samples.push((series_name(&format!("{name}_sum"), &with("")), sum));
    samples.push((series_name(&format!("{name}_count"), &with("")), count));
    samples
}

/// A family of one series.
fn one(name: &'static str, help: &'static str, kind: &'static str, value: u64) -> Family {
    Family {
        name,
        help,
        kind,
        samples: vec![(name.to_owned(), value)],
    }
}

/// A family with one label.
fn labelled(
    name: &'static str,
    help: &'static str,
    kind: &'static str,
    (label, values): (&str, &BTreeMap<&str, u64>),
) -> Family {
    let samples = values
        .iter()
        .map(|(value_label, value)| {
            let labels = format!("{label}=\"{}\"", escape(value_label));
            (series_name(name, &labels), *value)
        })
        .collect();
    Family {
        name,
        help,
        kind,
        samples,
    }
}

/// A label value as the text format writes it.
pub(crate) fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Sound sent to each member of each Setu router, from their spend books.
fn sound_sent_family(counts: &Counts) -> Family {
    let sent = counts.spend_books.iter().flat_map(|(router, book)| {
        book.sent_ms().into_iter().map(move |(member, ms)| {
            let labels = format!(
                "router=\"{}\",member=\"{}\"",
                escape(router),
                escape(&member)
            );
            (series_name("shruti_sound_sent_ms_total", &labels), ms)
        })
    });
    Family {
        name: "shruti_sound_sent_ms_total",
        help: "Milliseconds of sound sent to each member of a Setu router, hedges included.",
        kind: "counter",
        samples: sent.collect(),
    }
}
