//! The admin listener (`[admin]`): what the host does without a session, as `docs/host-api.md`
//! writes. Open, list and end dictations; grant and take back rights; pull the committed events
//! and ack them. It listens on its own address; a request from a peer not in `allowed_from`, or
//! without the admin token, is refused before its body is read.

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
use crate::served::{Peer, Served};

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
    /// Each host-opened dictation's profile and label.
    labels: Mutex<BTreeMap<String, (String, Option<String>)>>,
    /// Lost reports not yet pulled (each pull takes those of its tenant).
    lost: Mutex<Vec<shruti_server::Lost>>,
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

/// The admin routes on their state.
pub fn router(served: Arc<Served>, plan: AdminPlan) -> Router {
    let state = Arc::new(AdminState {
        served,
        hooks: plan.hooks.clone(),
        plan,
        labels: Mutex::new(BTreeMap::new()),
        lost: Mutex::new(Vec::new()),
    });
    Router::new()
        .route("/v1/admin/dictations", post(open).get(list))
        .route("/v1/admin/dictations/{id}/end", post(end))
        .route("/v1/admin/grants", post(grant).delete(ungrant))
        .route("/v1/admin/commits", get(commits))
        .route("/v1/admin/commits/ack", post(ack))
        .route("/v1/admin/live", post(live).get(live_state))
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

/// The fields of an open: profile (required), onBehalfOf, tenant and label (optional); every
/// problem at once.
type OpenFields = (String, Option<String>, Option<String>, Option<String>);

fn open_fields(object: &serde_json::Map<String, Value>) -> Result<OpenFields, Response> {
    let profile = optional_name(object, "profile")
        .and_then(|found| found.ok_or_else(|| field_problem("profile", "required")));
    let person = optional_name(object, "onBehalfOf");
    let tenant = optional_name(object, "tenant");
    let label = optional_name(object, "label");
    let problems: Vec<Value> = [
        profile.as_ref().err(),
        person.as_ref().err(),
        tenant.as_ref().err(),
        label.as_ref().err(),
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect();
    match (profile, person, tenant, label) {
        (Ok(profile), Ok(person), Ok(tenant), Ok(label)) => Ok((profile, person, tenant, label)),
        _ => Err(answer(
            StatusCode::BAD_REQUEST,
            &json!({ "problems": problems }),
        )),
    }
}

/// A field's problem, as one entry of a `problems` list.
fn field_problem(key: &str, problem: &str) -> Value {
    json!({ "path": key, "problem": problem })
}

/// An optional host name field: 1 to 128 characters, no control character.
fn optional_name(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, Value> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text))
            if !text.is_empty()
                && text.chars().count() <= hooks::NAME_CHARS_MAX
                && !text.chars().any(char::is_control) =>
        {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(field_problem(key, "expected 1 to 128 characters")),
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

/// The owner's parts: (tenant, principal, person), from the name the hub counts limits against.
fn owner_parts(owner: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    let Some(owner) = owner else {
        return (None, None, None);
    };
    let (principal, person) = match owner.split_once('\u{0}') {
        Some((principal, person)) => (principal, Some(person.to_owned())),
        None => (owner, None),
    };
    let (principal, tenant) = hooks::split(principal);
    (
        tenant.map(str::to_owned),
        Some(principal.to_owned()),
        person,
    )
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
        let id = state
            .served
            .hub
            .open_unattended(&profile, &owner)
            .map_err(|refusal| problem(StatusCode::CONFLICT, "", &format!("{refusal:?}")))?;
        let mut labels = state.labels.lock().unwrap_or_else(PoisonError::into_inner);
        let _old = labels.insert(id.as_str().to_owned(), (profile, label));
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
    let labels = state
        .labels
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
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
        let (profile, label) = labels.get(id.as_str()).cloned().unwrap_or_default();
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
        hooks.grant(&id, &person, HostGrant { roles, until_ms });
        Ok(())
    })();
    match granted {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused,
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
    let taken = (|| {
        let object = body_of(&body)?;
        let id = name(&object, "dictationId")?;
        let person = name(&object, "person")?;
        let reason = name(&object, "reason")?;
        if let Some(hooks) = &state.hooks {
            hooks.ungrant(&id, &person, &reason);
        }
        let parsed = dictation(&id, "dictationId")?;
        state.served.hub.revoke_for(&person, &parsed, Some(&reason));
        Ok(())
    })();
    match taken {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused,
    }
}

/// `GET /v1/admin/commits?tenant=&max=&waitMs=`: events after each dictation's ack, oldest
/// dictation first; waits up to `waitMs` when there are none.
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
        let found = pull(&state, tenant.as_deref(), max);
        if !found.is_empty() || tokio::time::Instant::now() >= until {
            return answer(StatusCode::OK, &json!({ "commits": found }));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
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

/// The commits of one pull: lost reports first, then events.
fn pull(state: &AdminState, tenant: Option<&str>, max: usize) -> Vec<Value> {
    let hub = &state.served.hub;
    let mut found = lost_for(state, tenant);
    found.extend(sound_failures(state));
    for id in hub.dictation_ids() {
        if found.len() >= max {
            break;
        }
        let Some(status) = hub.status(&id) else {
            continue;
        };
        let (owner_tenant, _principal, person) = owner_parts(status.owner.as_deref());
        if tenant.is_some() && owner_tenant.as_deref() != tenant {
            continue;
        }
        let room = max.saturating_sub(found.len());
        for event in hub.events_after(&id, Seq(0), room).unwrap_or_default() {
            let mut value = event_json(&event);
            if let Some(mark) = state.served.marks.of_event(id.as_str(), &event) {
                crate::marks::add_to_event(&mut value, &mark);
            }
            found.push(json!({
                "dictationId": id.as_str(), "tenant": owner_tenant, "onBehalfOf": person,
                "seq": event.seq.0, "event": value,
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
