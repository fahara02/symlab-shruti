//! Every transport behind one router: the HTTP routes, the WebSocket path and the gRPC service,
//! so one listener serves them all over HTTP/1.1 and HTTP/2. A host may also merge this router
//! into its own axum server.

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use axum::routing::{any, delete, get, post};

use crate::grpc::HubService;
use crate::served::{Served, Who};
use crate::{guard, http, pages, ws};

/// The path of the WebSocket transport.
pub const WEBSOCKET_PATH: &str = "/v1/ws";

/// The gRPC reflection service (v1) for the hub's proto, so tools need no proto file. It tells
/// the shape of the service and nothing else. `None` if the descriptor cannot be read.
fn reflection() -> Option<
    tonic_reflection::server::v1::ServerReflectionServer<
        impl tonic_reflection::server::v1::ServerReflection,
    >,
> {
    tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(crate::proto::DESCRIPTOR)
        .build_v1()
        .ok()
}

/// Anything else: 404 (a gRPC client reads it as unimplemented).
async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// The path of the monitoring numbers.
pub const METRICS_PATH: &str = "/metrics";

/// `GET /metrics` on the main listener: the numbers in the Prometheus text format, for a caller
/// with the role `metrics` only (every caller on this computer under `allow-local`).
async fn metrics(State(served): State<Arc<Served>>, Who(caller): Who) -> Response {
    let allowed = caller
        .as_ref()
        .is_some_and(|caller| served.identify.may_read_metrics(caller));
    if !allowed {
        return StatusCode::FORBIDDEN.into_response();
    }
    open_metrics(State(served)).await
}

/// `GET /metrics` with no caller check, for a listener of its own (`metrics_address`).
pub async fn open_metrics(State(served): State<Arc<Served>>) -> Response {
    let text = served.metrics.render(Some(&served.hub));
    let kind = "text/plain; version=0.0.4; charset=utf-8";
    ([(axum::http::header::CONTENT_TYPE, kind)], text).into_response()
}

/// A router with only the monitoring numbers, open to whoever reaches its listener.
pub fn metrics_router(served: Arc<Served>) -> Router {
    Router::new()
        .route(METRICS_PATH, get(open_metrics))
        .route("/healthz", get(pages::alive))
        .route("/readyz", get(pages::ready))
        .with_state(served)
}

/// The router of every transport on a server's shared state. Under `allow-local`
/// ([`crate::ServeOptions::local_only`]) every request must name a loopback host.
pub fn router(served: Arc<Served>) -> Router {
    let mut grpc = tonic::service::Routes::new(HubService::server(Arc::clone(&served)));
    if let Some(reflection) = reflection() {
        grpc = grpc.add_service(reflection);
    }
    let bytes_max = served.limits.message_bytes_max;
    let console = served.options.console;
    let local_only = served.options.local_only;
    let routes = Router::new()
        .route("/v1/describe", get(http::describe))
        .route("/v1/sessions", post(http::open))
        .route("/v1/sessions/{session}", delete(http::leave))
        .route("/v1/sessions/{session}/events", get(http::events))
        .route("/v1/sessions/{session}/commands", post(http::command))
        .route("/v1/sessions/{session}/sound", post(http::sound))
        .route(WEBSOCKET_PATH, any(ws::upgrade))
        .route(METRICS_PATH, get(metrics))
        .route("/healthz", get(pages::alive))
        .route("/readyz", get(pages::ready))
        .layer(DefaultBodyLimit::max(bytes_max))
        .with_state(served)
        .merge(grpc.into_axum_router())
        .fallback(not_found);
    let routes = if console {
        routes.route("/", get(pages::console))
    } else {
        routes
    };
    if local_only {
        routes.layer(axum::middleware::from_fn(guard::loopback_hosts_only))
    } else {
        routes
    }
}
