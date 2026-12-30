//! An optional OTLP export, off by default: with `[nadi.otlp]` in the config the server posts
//! its metrics, every `every_seconds`, as OTLP/HTTP JSON to `<endpoint>/v1/metrics`, and with
//! `traces = true` a span per heard part (cut to phrase, in the dictation's trace, carrying
//! `dictationId` and `partSeq`) to `<endpoint>/v1/traces`. It is built from the same families as
//! `GET /metrics`, with the HTTP client the hooks use: no OpenTelemetry crate. Counters become
//! cumulative monotonic sums, gauges gauges and histograms explicit-bucket histograms; a series
//! kept in milliseconds whose Prometheus name ends in `_seconds` is sent as `…_ms`. A failed post
//! is logged and dropped: the next one carries the cumulative numbers again.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::trace::TraceParent;
use crate::exposition::Family;
use crate::served::Served;

/// The most a post to the collector may take.
const POST_TIMEOUT: Duration = Duration::from_secs(10);

/// Where and how often the export goes, from the config.
#[derive(Clone)]
pub struct OtlpPlan {
    /// The collector's base address (`http://collector:4318`), without `/v1/…`.
    pub endpoint: String,
    /// The time between exports.
    pub every: Duration,
    /// Whether part spans go too.
    pub traces: bool,
    /// A token sent as `Authorization: Bearer`, if any.
    pub token: Option<String>,
}

impl std::fmt::Debug for OtlpPlan {
    /// No address and no token.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OtlpPlan")
            .field("every", &self.every)
            .field("traces", &self.traces)
            .finish_non_exhaustive()
    }
}

/// One heard part as a span: from its cut to its phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSpan {
    /// The trace.
    pub trace_id: String,
    /// The part's span.
    pub span_id: String,
    /// The hub's span of the dictation.
    pub parent_id: String,
    /// The dictation.
    pub dictation: String,
    /// The part.
    pub part: u32,
    /// When the cut came, in nanoseconds since the epoch.
    pub start_ns: u64,
    /// When the phrase came.
    pub end_ns: u64,
}

impl PartSpan {
    /// The span of a part under the hub's span, from a cut at `cut` to `now`.
    #[must_use]
    pub fn new(
        hub: &TraceParent,
        (dictation, part): (&str, u32),
        cut: Instant,
        now: SystemTime,
    ) -> PartSpan {
        let end_ns = unix_ns(now);
        let took = u64::try_from(cut.elapsed().as_nanos()).unwrap_or(u64::MAX);
        PartSpan {
            trace_id: hub.trace_id.clone(),
            span_id: hub.part_span_id(part),
            parent_id: hub.parent_id.clone(),
            dictation: dictation.to_owned(),
            part,
            start_ns: end_ns.saturating_sub(took),
            end_ns,
        }
    }
}

/// The export's task, when the plan has one.
#[must_use]
pub fn spawn(plan: Option<OtlpPlan>, served: &Arc<Served>) -> Option<tokio::task::JoinHandle<()>> {
    plan.map(|plan| tokio::spawn(run(Arc::clone(served), plan)))
}

/// Exports until the server shuts down.
pub async fn run(served: Arc<Served>, plan: OtlpPlan) {
    if plan.traces {
        served.metrics.nadi().keep_spans();
    }
    let start_ns = unix_ns(SystemTime::now());
    let mut shutdown = served.shutdown.clone();
    let mut ticks = tokio::time::interval(plan.every.max(Duration::from_secs(1)));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let _first = ticks.tick().await;
    loop {
        tokio::select! {
            _ = ticks.tick() => {}
            _ = shutdown.changed() => return,
        }
        let posts = bodies(&served, plan.traces, start_ns);
        let plan = plan.clone();
        let _done = tokio::task::spawn_blocking(move || post_all(&plan, posts)).await;
    }
}

/// What one export posts: the metrics, and the part spans waiting when traces are on.
fn bodies(served: &Served, traces: bool, start_ns: u64) -> Vec<(&'static str, Value)> {
    let site = served.metrics.nadi().site().map(str::to_owned);
    let now_ns = unix_ns(SystemTime::now());
    let families = crate::exposition::families(&served.metrics, Some(&served.hub));
    let mut posts = vec![(
        "/v1/metrics",
        metrics_json(&families, site.as_deref(), (start_ns, now_ns)),
    )];
    let spans = served.metrics.nadi().take_spans();
    if traces && !spans.is_empty() {
        posts.push(("/v1/traces", spans_json(&spans, site.as_deref())));
    }
    posts
}

/// Posts each body; a failure is logged.
fn post_all(plan: &OtlpPlan, posts: Vec<(&'static str, Value)>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(POST_TIMEOUT))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    for (path, body) in posts {
        let url = format!("{}{path}", plan.endpoint.trim_end_matches('/'));
        let mut request = agent.post(&url).header("Content-Type", "application/json");
        if let Some(token) = &plan.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let status = request
            .send(body.to_string())
            .map_or(0, |response| response.status().as_u16());
        if !(200..=299).contains(&status) {
            crate::log::line("otlp-failed", &[("path", &path), ("status", &status)]);
        }
    }
}

/// The resource of every export: the service and the host's site.
fn resource(site: Option<&str>) -> Value {
    let mut attributes = vec![attribute("service.name", "shruti-server")];
    if let Some(site) = site {
        attributes.push(attribute("site", site));
    }
    json!({ "attributes": attributes })
}

/// The families as an OTLP `ExportMetricsServiceRequest` in JSON.
#[must_use]
pub(crate) fn metrics_json(
    families: &[Family],
    site: Option<&str>,
    (start_ns, now_ns): (u64, u64),
) -> Value {
    let times = (start_ns.to_string(), now_ns.to_string());
    let metrics: Vec<Value> = families
        .iter()
        .filter(|family| !family.samples.is_empty())
        .map(|family| metric_json(family, &times))
        .collect();
    json!({ "resourceMetrics": [{
        "resource": resource(site),
        "scopeMetrics": [{ "scope": { "name": "shruti-serve" }, "metrics": metrics }],
    }] })
}

/// One family as an OTLP metric.
fn metric_json(family: &Family, (start, now): &(String, String)) -> Value {
    let name = family
        .name
        .strip_suffix("_seconds")
        .map_or_else(|| family.name.to_owned(), |stem| format!("{stem}_ms"));
    let point = |labels: &[(String, String)], value: u64| {
        json!({ "attributes": attributes(labels), "startTimeUnixNano": start,
            "timeUnixNano": now, "asInt": value.to_string() })
    };
    let points = || -> Vec<Value> {
        family
            .samples
            .iter()
            .map(|(series, value)| point(&split_series(series).1, *value))
            .collect()
    };
    let data = match family.kind {
        "counter" => json!({ "sum": { "aggregationTemporality": 2, "isMonotonic": true,
            "dataPoints": points() } }),
        "histogram" => json!({ "histogram": { "aggregationTemporality": 2,
            "dataPoints": histogram_points(family, (start, now)) } }),
        _ => json!({ "gauge": { "dataPoints": points() } }),
    };
    let mut metric = json!({ "name": name, "description": family.help });
    if let (Some(metric), Some(data)) = (metric.as_object_mut(), data.as_object()) {
        metric.extend(data.clone());
    }
    metric
}

/// A histogram's data points, one per label set: buckets back from cumulative to each.
fn histogram_points(family: &Family, (start, now): (&str, &str)) -> Vec<Value> {
    let mut sets: BTreeMap<Vec<(String, String)>, Histogram> = BTreeMap::new();
    for (series, value) in &family.samples {
        let (name, mut labels) = split_series(series);
        let le = labels
            .iter()
            .position(|(key, _)| key == "le")
            .map(|at| labels.remove(at).1);
        let set = sets.entry(labels).or_default();
        if name.ends_with("_count") {
            set.count = *value;
        } else if name.ends_with("_sum") {
            set.sum = *value;
        } else if let Some(le) = le.filter(|le| le != "+Inf") {
            set.buckets.push((le, *value));
        }
    }
    sets.into_iter()
        .map(|(labels, set)| {
            let (bounds, counts) = set.each();
            json!({ "attributes": attributes(&labels), "startTimeUnixNano": start,
                "timeUnixNano": now, "count": set.count.to_string(), "sum": set.sum,
                "bucketCounts": counts, "explicitBounds": bounds })
        })
        .collect()
}

/// One histogram's series gathered back.
#[derive(Default)]
struct Histogram {
    buckets: Vec<(String, u64)>,
    count: u64,
    sum: u64,
}

impl Histogram {
    /// The bounds as numbers and the count in each bucket, `+Inf` last.
    fn each(&self) -> (Vec<u64>, Vec<String>) {
        let mut before = 0_u64;
        let mut counts = Vec::new();
        let mut bounds = Vec::new();
        for (le, cumulative) in &self.buckets {
            bounds.push(le.parse::<u64>().unwrap_or(u64::MAX));
            counts.push(cumulative.saturating_sub(before).to_string());
            before = *cumulative;
        }
        counts.push(self.count.saturating_sub(before).to_string());
        (bounds, counts)
    }
}

/// The spans as an OTLP `ExportTraceServiceRequest` in JSON.
#[must_use]
pub fn spans_json(spans: &[PartSpan], site: Option<&str>) -> Value {
    let spans: Vec<Value> = spans
        .iter()
        .map(|span| {
            json!({ "traceId": span.trace_id, "spanId": span.span_id,
                "parentSpanId": span.parent_id, "name": "shruti.part", "kind": 2,
                "startTimeUnixNano": span.start_ns.to_string(),
                "endTimeUnixNano": span.end_ns.to_string(),
                "attributes": [attribute("dictationId", &span.dictation),
                    json!({ "key": "partSeq", "value": { "intValue": span.part.to_string() } })] })
        })
        .collect();
    json!({ "resourceSpans": [{
        "resource": resource(site),
        "scopeSpans": [{ "scope": { "name": "shruti-serve" }, "spans": spans }],
    }] })
}

/// A string attribute.
fn attribute(key: &str, value: &str) -> Value {
    json!({ "key": key, "value": { "stringValue": value } })
}

/// Labels as attributes.
fn attributes(labels: &[(String, String)]) -> Vec<Value> {
    labels
        .iter()
        .map(|(key, value)| attribute(key, value))
        .collect()
}

/// A series' name and labels, its label values unescaped (`\\`, `\"`, `\n`).
#[must_use]
pub fn split_series(series: &str) -> (String, Vec<(String, String)>) {
    let Some((name, rest)) = series.split_once('{') else {
        return (series.to_owned(), Vec::new());
    };
    let mut labels = Vec::new();
    let mut chars = rest.chars();
    loop {
        let key: String = chars.by_ref().take_while(|letter| *letter != '=').collect();
        let key = key.trim_start_matches(',').to_owned();
        if key.is_empty() || key == "}" || chars.next() != Some('"') {
            break;
        }
        labels.push((key, unescaped(&mut chars)));
    }
    (name.to_owned(), labels)
}

/// A label value up to its closing quote.
fn unescaped(chars: &mut std::str::Chars<'_>) -> String {
    let mut value = String::new();
    while let Some(letter) = chars.next() {
        match (letter, letter == '\\') {
            (_, true) => match chars.next() {
                Some('n') => value.push('\n'),
                Some(other) => value.push(other),
                None => break,
            },
            ('"', false) => break,
            (other, false) => value.push(other),
        }
    }
    value
}

/// Nanoseconds since the epoch.
fn unix_ns(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
    })
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    // covers: REQ-NADI-007
    #[test]
    fn series_are_split_back_into_labels() {
        let (name, labels) = split_series("shruti_x_bucket{site=\"a\\\"b\",le=\"50\"}");
        assert_eq!(name, "shruti_x_bucket");
        assert_eq!(
            labels,
            vec![
                ("site".to_owned(), "a\"b".to_owned()),
                ("le".to_owned(), "50".to_owned())
            ]
        );
        assert_eq!(split_series("shruti_y").1, Vec::new());
    }

    // covers: REQ-NADI-007
    #[test]
    fn families_become_otlp_metrics_and_spans_carry_ids_only() {
        let metrics = crate::Metrics::new();
        metrics.nadi().frame_handled(Duration::from_micros(80));
        let families = crate::exposition::families(&metrics, None);
        let body = metrics_json(&families, Some("north-1"), (1, 2));
        let list = body["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
            .as_array()
            .unwrap();
        let named = |name: &str| list.iter().find(|metric| metric["name"] == name).unwrap();
        let frames = &named("shruti_frame_handling_us")["histogram"]["dataPoints"][0];
        assert_eq!(frames["count"], "1");
        assert_eq!(frames["bucketCounts"][1], "1");
        assert_eq!(frames["explicitBounds"][0], 50);
        assert_eq!(named("shruti_steps_total")["sum"]["isMonotonic"], true);
        assert!(named("shruti_draining").get("gauge").is_some());
        let resource = &body["resourceMetrics"][0]["resource"]["attributes"];
        assert_eq!(resource[1]["value"]["stringValue"], "north-1");
        let hub = TraceParent::parse("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01")
            .unwrap()
            .hub_span();
        let span = PartSpan::new(&hub, ("d-1", 4), Instant::now(), SystemTime::now());
        let spans = spans_json(&[span], None);
        let first = &spans["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
        assert_eq!(first["traceId"], "4bf92f3577b34da6a3ce929d0e0e4736");
        assert_eq!(first["parentSpanId"], hub.parent_id.as_str());
        assert_eq!(first["attributes"][1]["value"]["intValue"], "4");
    }
}
