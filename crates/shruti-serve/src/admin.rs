//! The admin listener (`[admin]`): what the host does without a session, as `docs/host-api.md`
//! writes. Open, list and end dictations; grant and take back rights; pull the committed events
//! and ack them; drain the server before a stop. It listens on its own address; a request from a
//! peer not in `allowed_from`, or without the admin token, is refused before its body is read.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use shruti_core::Seq;
use shruti_json::event_json;
use shruti_server::{Caller, DictationId, Role};

use crate::hooks::{self, HostGrant, HttpHooks};
use crate::notes;
use crate::served::{Peer, Served};

mod drain;
mod fields;
mod nadi;

use fields::{open_fields, owner_parts};

/// The admin listener's plan, from the config.
#[derive(Clone)]
pub struct AdminPlan {
    /// Where it listens.
    pub listen: SocketAddr,
    /// The peers that may call it.
    pub allowed_from: Vec<IpAddr>,
    /// The token every request carries.
    pub token: String,
    /// The host's HTTP hooks, for grants (set when the server starts).
    pub hooks: Option<Arc<HttpHooks>>,
    /// Where heard sound waits for its host (`forward_sound`), if anywhere.
    pub sound_spool: Option<std::path::PathBuf>,
    /// The spool's bound in bytes.
    pub sound_spool_bytes_max: u64,
    /// The spool, once the server made it.
    pub spool: Option<Arc<crate::forward::Spool>>,
}

impl std::fmt::Debug for AdminPlan {
    /// No token.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminPlan")
            .field("listen", &self.listen)
            .field("allowed_from", &self.allowed_from.len())
            .finish_non_exhaustive()
    }
}

/// What the admin routes share.
pub struct AdminState {
    served: Arc<Served>,
    hooks: Option<Arc<HttpHooks>>,
    plan: AdminPlan,
    /// Lost reports not yet pulled (each pull takes those of its tenant).
    lost: Mutex<Vec<shruti_server::Lost>>,
    /// Told whenever any dictation journals new events: a waiting pull wakes at once.
    news: Arc<tokio::sync::Notify>,
}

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

/// The admin routes on their state.
pub fn router(served: Arc<Served>, plan: AdminPlan) -> Router {
    // The grants given before a restart, noted on their dictations in the hub.
    if let Some(hooks) = &plan.hooks {
        notes::restore_grants(&served.hub, hooks);
    }
    let news = Arc::new(tokio::sync::Notify::new());
    let told = Arc::clone(&news);
    served.hub.on_news(Arc::new(move || told.notify_waiters()));
    let state = Arc::new(AdminState {
        served,
        hooks: plan.hooks.clone(),
        plan,
        lost: Mutex::new(Vec::new()),
        news,
    });
    Router::new()
        .route("/v1/admin/dictations", post(open).get(list))
        .route("/v1/admin/dictations/{id}/end", post(end))
        .route("/v1/admin/grants", post(grant).delete(ungrant))
        .route("/v1/admin/commits", get(commits))
        .route("/v1/admin/commits/ack", post(ack))
        .route("/v1/admin/live", post(live).get(live_state))
        .route("/v1/admin/drain", post(drain::drain))
        .route("/v1/admin/duplicates", post(nadi::duplicates))
        .with_state(state)
}

/// A JSON answer.
fn answer(status: StatusCode, value: &Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        value.to_string(),
    )
        .into_response()
}

/// A problem answer.
fn problem(status: StatusCode, path: &str, problem: &str) -> Response {
    answer(status, &json!({ "problem": problem, "path": path }))
}

/// Equal without telling how far they matched.
fn same(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0_u8, |seen, (a, b)| seen | (a ^ b))
            == 0
}

/// Refuses a peer not allowed or a request without the admin token.
fn guard(state: &AdminState, headers: &HeaderMap, peer: Option<Peer>) -> Option<Response> {
    let allowed = peer.is_some_and(|Peer(peer)| state.plan.allowed_from.contains(&peer.ip()));
    if !allowed {
        return Some(StatusCode::FORBIDDEN.into_response());
    }
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if !bearer.is_some_and(|token| same(token, &state.plan.token)) {
        return Some(StatusCode::UNAUTHORIZED.into_response());
    }
    None
}

/// A request that passed the guard: from an allowed peer, with the admin token.
pub struct Admitted;

impl axum::extract::FromRequestParts<Arc<AdminState>> for Admitted {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &Arc<AdminState>,
    ) -> Result<Admitted, Response> {
        let peer = parts.extensions.get::<Peer>().copied();
        guard(state, &parts.headers, peer).map_or(Ok(Admitted), Err)
    }
}

/// The body as a JSON object, or the problem.
fn body_of(body: &str) -> Result<serde_json::Map<String, Value>, Response> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(problem(
            StatusCode::BAD_REQUEST,
            "",
            "expected a JSON object",
        )),
    }
}

/// A host name field: 1 to 128 characters, no control character.
fn name(object: &serde_json::Map<String, Value>, key: &str) -> Result<String, Response> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty() && text.chars().count() <= hooks::NAME_CHARS_MAX)
        .filter(|text| !text.chars().any(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| problem(StatusCode::BAD_REQUEST, key, "expected 1 to 128 characters"))
}

/// A dictation id field or path.
fn dictation(text: &str, path: &str) -> Result<DictationId, Response> {
    DictationId::parse(text)
        .ok_or_else(|| problem(StatusCode::BAD_REQUEST, path, "expected a dictation id"))
}

/// `POST /v1/admin/dictations`.
async fn open(State(state): State<Arc<AdminState>>, _admitted: Admitted, body: String) -> Response {
    let opened = (|| {
        let object = body_of(&body)?;
        let (profile, person, tenant, label) = open_fields(&object)?;
        let principal =
            tenant.map_or_else(|| "host".to_owned(), |tenant| format!("{tenant}\u{1f}host"));
        let owner = Caller::new(&principal)
            .acting_for(person.as_deref())
            .accountable();
        // The label is kept with the owner and profile beside the journal: a restart keeps it.
        let noted: BTreeMap<String, String> = label
            .into_iter()
            .map(|label| (notes::LABEL.to_owned(), label))
            .collect();
        let id = state
            .served
            .hub
            .open_unattended_noted(&profile, &owner, &noted)
            .map_err(drain::open_refused)?;
        Ok(id)
    })();
    match opened {
        Ok(id) => answer(StatusCode::CREATED, &json!({ "dictationId": id.as_str() })),
        Err(refused) => refused,
    }
}

/// `GET /v1/admin/dictations?onBehalfOf=&tenant=`.
async fn list(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    let hub = &state.served.hub;
    let mut found = Vec::new();
    for id in hub.dictation_ids() {
        let Some(status) = hub.status(&id) else {
            continue;
        };
        let (tenant, _principal, person) = owner_parts(status.owner.as_deref());
        let wanted = |key: &str, have: &Option<String>| {
            query
                .get(key)
                .is_none_or(|want| have.as_deref() == Some(want.as_str()))
        };
        if !wanted("onBehalfOf", &person) || !wanted("tenant", &tenant) {
            continue;
        }
        let profile = status.profile.clone().unwrap_or_default();
        let label = status.notes.get(notes::LABEL).cloned();
        found.push(json!({
            "dictationId": id.as_str(), "profile": profile, "onBehalfOf": person, "tenant": tenant,
            "label": label, "sessions": status.sessions, "speaker": status.speaker,
            "latestSeq": status.latest.0, "ackedSeq": status.acked.0, "ended": status.ended,
        }));
    }
    answer(StatusCode::OK, &json!({ "dictations": found }))
}

/// `POST /v1/admin/dictations/{id}/end`.
async fn end(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    Path(id): Path<String>,
    body: String,
) -> Response {
    let id = match dictation(&id, "id") {
        Ok(id) => id,
        Err(refused) => return refused,
    };
    let reason = body_of(if body.trim().is_empty() { "{}" } else { &body })
        .ok()
        .and_then(|object| {
            object
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    if state.served.hub.end_for(&id, reason.as_deref()) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        problem(StatusCode::NOT_FOUND, "id", "no such dictation")
    }
}

/// `POST /v1/admin/grants`.
async fn grant(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    body: String,
) -> Response {
    let granted = (|| {
        let hooks = state.hooks.as_ref().ok_or_else(|| {
            problem(
                StatusCode::CONFLICT,
                "",
                "grants need authorise mode = \"http\"",
            )
        })?;
        let object = body_of(&body)?;
        let id = name(&object, "dictationId")?;
        let person = name(&object, "person")?;
        let roles = roles_of(&object)?;
        let until_ms = object.get("untilMs").and_then(Value::as_u64);
        let grant = HostGrant { roles, until_ms };
        keep_grant(&state, &id, &person, &grant)?;
        hooks.grant(&id, &person, grant);
        Ok(())
    })();
    match granted {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused,
    }
}

/// Notes a grant (or one taken back) on its dictation in the hub, so a restart keeps it; a grant
/// for a dictation the hub does not hold is kept by the hooks only. A note that could not be kept
/// is a 503 and changes nothing.
fn keep_grant(
    state: &AdminState,
    id: &str,
    person: &str,
    grant: &HostGrant,
) -> Result<(), Response> {
    let hub = &state.served.hub;
    let Some(parsed) = DictationId::parse(id).filter(|parsed| hub.status(parsed).is_some()) else {
        return Ok(());
    };
    let key = format!("{}{person}", notes::GRANT);
    if hub.note(&parsed, &key, Some(&notes::grant_note(grant))) {
        Ok(())
    } else {
        Err(problem(
            StatusCode::SERVICE_UNAVAILABLE,
            "",
            "the grant could not be kept",
        ))
    }
}

/// The roles of a grant.
fn roles_of(object: &serde_json::Map<String, Value>) -> Result<Vec<Role>, Response> {
    let names = object.get("roles").and_then(Value::as_array);
    let refused = || {
        problem(
            StatusCode::BAD_REQUEST,
            "roles",
            "expected speaker, editor or viewer",
        )
    };
    names
        .ok_or_else(refused)?
        .iter()
        .map(|role| match role.as_str() {
            Some("speaker") => Ok(Role::Speaker),
            Some("editor") => Ok(Role::Editor),
            Some("viewer") => Ok(Role::Viewer),
            _ => Err(refused()),
        })
        .collect()
}

/// `DELETE /v1/admin/grants`: the person's sessions there end at once, with the reason.
async fn ungrant(
    State(state): State<Arc<AdminState>>,
    _admitted: Admitted,
    body: String,
) -> Response {
    let began = std::time::Instant::now();
    let taken = (|| {
        let object = body_of(&body)?;
        let id = name(&object, "dictationId")?;
        let person = name(&object, "person")?;
        let reason = name(&object, "reason")?;
        let parsed = dictation(&id, "dictationId")?;
        if let Some(hooks) = &state.hooks {
            let taken_back = HostGrant {
                roles: Vec::new(),
                until_ms: None,
            };
            keep_grant(&state, &id, &person, &taken_back)?;
            hooks.ungrant(&id, &person, &reason);
        }
        state.served.hub.revoke_for(&person, &parsed, Some(&reason));
        Ok(())
    })();
    match taken {
        Ok(()) => {
            state
                .served
                .metrics
                .nadi()
                .consent_withdrawn(began.elapsed());
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refused) => refused,
    }
}

/// `GET /v1/admin/commits?tenant=&max=&waitMs=`: events after each dictation's ack, oldest
/// dictation first; waits up to `waitMs` when there are none. A waiting pull wakes as soon as any
/// dictation journals new events (also one opened after it began), and looks again every
/// [`LOOK_AGAIN_MS`] for the reports that come without news. Reading the events never waits for a
/// dictation busy hearing one of its parts.
async fn commits(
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
async fn ack(State(state): State<Arc<AdminState>>, _admitted: Admitted, body: String) -> Response {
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

/// The live pass's kill switch: `{"on": false}` stops live words for every dictation at once,
/// `{"on": true}` starts them again. The record path is never touched.
async fn live(State(state): State<Arc<AdminState>>, _admitted: Admitted, body: String) -> Response {
    let object = match body_of(&body) {
        Ok(object) => object,
        Err(refused) => return refused,
    };
    let Some(on) = object.get("on").and_then(Value::as_bool) else {
        return (StatusCode::BAD_REQUEST, "on: true or false").into_response();
    };
    state.served.metrics.stop_live(!on);
    live_state(State(state), _admitted).await
}

/// Whether the live pass is on.
async fn live_state(State(state): State<Arc<AdminState>>, _admitted: Admitted) -> Response {
    let on = !state.served.metrics.live_stopped();
    let body = serde_json::json!({ "on": on }).to_string();
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}
