//! The committer's side of the admin listener: pull the committed events after each
//! dictation's ack (waiting for news when there are none), with the reports that come without
//! events, and ack what the host stored.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use shruti_core::Seq;
use shruti_json::event_json;
use shruti_server::DictationId;

use super::fields::owner_parts;
use super::{AdminState, Admitted, answer, body_of, nadi};

/// The sound that could not be forwarded, for the committer.
fn sound_failures(state: &AdminState) -> Vec<Value> {
    let Some(spool) = &state.plan.spool else {
        return Vec::new();
    };
    spool
        .take_failed()
        .into_iter()
        .map(|(dictation, part, why)| {
            json!({
                "kind": "soundNotForwarded", "dictationId": dictation, "part": part, "why": why,
            })
        })
        .collect()
}

/// The longest a pull waits for news.
const WAIT_MS_MAX: u64 = 60_000;
/// The most events one pull gives.
const PULL_MAX: usize = 1_000;
/// How often a waiting pull looks again with no news, for reports that come without it (lost
/// parts, sound not forwarded, device statistics).
const LOOK_AGAIN_MS: u64 = 200;

/// `GET /v1/admin/commits?tenant=&max=&waitMs=`: events after each dictation's ack, oldest
/// dictation first; waits up to `waitMs` when there are none. A waiting pull wakes as soon as any
/// dictation journals new events (also one opened after it began), and looks again every
/// [`LOOK_AGAIN_MS`] for the reports that come without news. Reading the events never waits for a
/// dictation busy hearing one of its parts.
pub(super) async fn commits(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    let number = |key: &str, default: u64| {
        query
            .get(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let max = usize::try_from(number("max", 200))
        .unwrap_or(PULL_MAX)
        .clamp(1, PULL_MAX);
    let wait = Duration::from_millis(number("waitMs", 0).min(WAIT_MS_MAX));
    let tenant = query.get("tenant").cloned();
    let start = tokio::time::Instant::now();
    let until = start.checked_add(wait).unwrap_or(start);
    loop {
        // Waiting for news before looking, so news told while it looks is not missed.
        let news = state.news.notified();
        tokio::pin!(news);
        let _waiting = news.as_mut().enable();
        let found = pull(&state, tenant.as_deref(), max);
        let now = tokio::time::Instant::now();
        if !found.is_empty() || now >= until {
            return answer(StatusCode::OK, &json!({ "commits": found }));
        }
        let again = now
            .checked_add(Duration::from_millis(LOOK_AGAIN_MS))
            .unwrap_or(until)
            .min(until);
        tokio::select! {
            () = &mut news => {}
            () = tokio::time::sleep_until(again) => {}
        }
    }
}

/// The lost reports of a tenant (or of every tenant), each given once.
fn lost_for(state: &AdminState, tenant: Option<&str>) -> Vec<Value> {
    let mut found = Vec::new();
    let mut lost = state.lost.lock().unwrap_or_else(PoisonError::into_inner);
    lost.extend(state.served.hub.take_lost());
    lost.retain(|report| {
        let (report_tenant, _principal, person) = owner_parts(report.owner.as_deref());
        if tenant.is_some() && report_tenant.as_deref() != tenant {
            return true;
        }
        found.push(json!({
            "kind": "lost", "dictationId": report.dictation.as_str(), "tenant": report_tenant,
            "onBehalfOf": person, "fromSeq": report.from.0, "toSeq": report.to.0,
            "phrases": report.phrases, "words": report.words,
        }));
        false
    });
    found
}

/// The parts clients lost on their devices (`lostOnDevice`) of a tenant (or of every tenant),
/// each given once.
fn device_lost_for(state: &AdminState, tenant: Option<&str>) -> Vec<Value> {
    let of_tenant = |report: &crate::device_lost::Report| {
        tenant.is_none() || owner_parts(report.owner.as_deref()).0.as_deref() == tenant
    };
    state
        .served
        .device_lost
        .take(of_tenant)
        .into_iter()
        .map(|report| {
            let (report_tenant, _principal, person) = owner_parts(report.owner.as_deref());
            json!({
                "kind": "lostOnDevice", "dictationId": report.dictation, "tenant": report_tenant,
                "onBehalfOf": person, "part": report.lost.part, "last": report.lost.last,
                "why": report.lost.why, "bytes": report.lost.bytes,
            })
        })
        .collect()
}

/// The commits of one pull: lost reports first, then events.
fn pull(state: &AdminState, tenant: Option<&str>, max: usize) -> Vec<Value> {
    let hub = &state.served.hub;
    let mut found = lost_for(state, tenant);
    found.extend(sound_failures(state));
    found.extend(device_lost_for(state, tenant));
    found.extend(nadi::pulled(state, tenant));
    for id in hub.dictation_ids() {
        if found.len() >= max {
            break;
        }
        // Neither the owner nor the events wait for a dictation busy hearing.
        let owner = hub.owner_of(&id);
        let (owner_tenant, _principal, person) = owner_parts(owner.as_deref());
        if tenant.is_some() && owner_tenant.as_deref() != tenant {
            continue;
        }
        let room = max.saturating_sub(found.len());
        let trace = state.served.metrics.nadi().traceparent(id.as_str());
        for event in hub.events_after(&id, Seq(0), room).unwrap_or_default() {
            let mut value = event_json(&event);
            if let Some(mark) = state.served.marks.of_event(id.as_str(), &event) {
                crate::marks::add_to_event(&mut value, &mark);
            }
            found.push(json!({
                "dictationId": id.as_str(), "tenant": owner_tenant, "onBehalfOf": person,
                "seq": event.seq.0, "event": value, "traceparent": trace,
            }));
        }
    }
    found
}

/// `POST /v1/admin/commits/ack`.
pub(super) async fn ack(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    body: String,
) -> Response {
    let object = match body_of(&body) {
        Ok(object) => object,
        Err(refused) => return refused,
    };
    let acks = object
        .get("acks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for one in acks {
        let id = one
            .get("dictationId")
            .and_then(Value::as_str)
            .and_then(DictationId::parse);
        let seq = one.get("seq").and_then(Value::as_u64);
        if let (Some(id), Some(seq)) = (id, seq) {
            let _known = state.served.hub.ack(&id, Seq(seq));
            state.served.metrics.nadi().acked(id.as_str(), seq);
        }
    }
    StatusCode::NO_CONTENT.into_response()
}
