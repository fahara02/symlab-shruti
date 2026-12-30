//! What Nadi gives the host on its admin listener: the devices' stats (`deviceStats`) and the
//! alerts (`alert`) in the committer's pull, each once, and `POST /v1/admin/duplicates`, where
//! the committer reports the duplicate record lines it refused and any that got through (P7).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use serde_json::{Value, json};

use super::fields::owner_parts;
use super::{AdminState, Admitted, body_of, problem};
use crate::nadi::stats::{Report, pull_json};

/// The devices' reports of a tenant (or of every tenant), then the alerts (only for a pull of
/// every tenant), each given once.
pub(super) fn pulled(state: &AdminState, tenant: Option<&str>) -> Vec<Value> {
    let nadi = state.served.metrics.nadi();
    let of_tenant = |report: &Report| {
        tenant.is_none() || owner_parts(report.owner.as_deref()).0.as_deref() == tenant
    };
    let mut found: Vec<Value> = nadi
        .devices
        .pull(of_tenant)
        .into_iter()
        .map(|report| {
            let (report_tenant, _principal, person) = owner_parts(report.owner.as_deref());
            json!({
                "kind": "deviceStats", "dictationId": report.dictation, "tenant": report_tenant,
                "onBehalfOf": person, "traceparent": nadi.traceparent(&report.dictation),
                "stats": pull_json(&report.stats),
            })
        })
        .collect();
    found.extend(nadi.pull_alerts(tenant));
    found
}

/// `POST /v1/admin/duplicates` with `{ "refused": n, "passed": n }`: what the committer saw since
/// its last report; a duplicate that passed raises a P7 alert. 204.
pub(super) async fn duplicates(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    body: String,
) -> Response {
    let object = match body_of(&body) {
        Ok(object) => object,
        Err(refused) => return refused,
    };
    let count = |key: &str| match object.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(value) => value.as_u64(),
    };
    let known = object.keys().all(|key| key == "refused" || key == "passed");
    match (count("refused"), count("passed"), known) {
        (Some(refused), Some(passed), true) => {
            state.served.metrics.nadi().duplicates(refused, passed);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => problem(
            StatusCode::BAD_REQUEST,
            "",
            "expected { refused, passed } as whole numbers",
        ),
    }
}
