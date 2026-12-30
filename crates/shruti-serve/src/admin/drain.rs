//! `POST /v1/admin/drain` with an optional `{ graceMs }`: the server drains and stops, as on
//! `SIGTERM` ([`crate::drain`]). It answers 202 at once; draining again changes nothing.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};
use shruti_server::Refusal;

use super::{AdminState, Admitted, answer, body_of, problem};
use crate::drain::DRAIN_GRACE_MAX;

/// `POST /v1/admin/drain`.
pub(super) async fn drain(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    body: String,
) -> Response {
    let grace = match grace_of(&body) {
        Ok(grace) => grace,
        Err(refused) => return refused,
    };
    state.served.drain.ring(grace);
    let grace_ms = grace.map(crate::drain::millis);
    answer(
        StatusCode::ACCEPTED,
        &json!({ "draining": true, "graceMs": grace_ms }),
    )
}

/// A host's open the hub refused: 503 `draining` (with `retryAfterMs` and `Retry-After`) while
/// it drains, 409 with the refusal's name otherwise.
pub(super) fn open_refused(refusal: Refusal) -> Response {
    if let Refusal::Draining { retry_after_ms } = refusal {
        let body = json!({ "problem": "draining", "path": "", "retryAfterMs": retry_after_ms });
        let mut response = answer(StatusCode::SERVICE_UNAVAILABLE, &body);
        let seconds = retry_after_ms.div_ceil(1_000).max(1);
        if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
            let _old = response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        return response;
    }
    problem(StatusCode::CONFLICT, "", &format!("{refusal:?}"))
}

/// The grace a drain asks for: none for an empty body or one without `graceMs`.
fn grace_of(body: &str) -> Result<Option<Duration>, Response> {
    if body.trim().is_empty() {
        return Ok(None);
    }
    let object = body_of(body)?;
    match object.get("graceMs") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(|ms| Some(Duration::from_millis(ms).min(DRAIN_GRACE_MAX)))
            .ok_or_else(|| {
                problem(
                    StatusCode::BAD_REQUEST,
                    "graceMs",
                    "expected a whole number of milliseconds",
                )
            }),
    }
}
