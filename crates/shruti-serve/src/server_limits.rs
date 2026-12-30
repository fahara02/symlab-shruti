//! The `[server]` section's limits for the listeners and the WebSocket: the metrics listener,
//! the origins allowed to open a WebSocket, idle time, connections per peer and pings.

use std::net::SocketAddr;

use std::time::Duration;

use crate::config::{ListenerPlan, ServerSection};
use crate::listen::ListenSettings;
use crate::served::TransportLimits;

/// The listener of the monitoring numbers alone, if one is named.
pub(crate) fn metrics_address(
    server: &ServerSection,
    problems: &mut Vec<String>,
) -> Option<SocketAddr> {
    server.metrics_address.as_ref().and_then(|address| {
        let parsed = address.parse::<SocketAddr>().ok();
        if parsed.is_none() {
            problems.push("server.metrics_address: expected host:port".to_owned());
        }
        parsed
    })
}

/// The time between WebSocket pings, at least a second.
pub(crate) fn websocket_ping(server: &ServerSection) -> std::time::Duration {
    server
        .websocket_ping_seconds
        .map_or(crate::served::WEBSOCKET_PING_DEFAULT, |seconds| {
            std::time::Duration::from_secs(seconds.max(1))
        })
}

/// The web origins allowed to open a WebSocket: each `scheme://host[:port]`, nothing more.
pub(crate) fn origins(server: &ServerSection, problems: &mut Vec<String>) -> Vec<String> {
    let listed = server.allowed_origins.clone().unwrap_or_default();
    for (at, origin) in listed.iter().enumerate() {
        let rest = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"));
        let plain =
            rest.is_some_and(|host| !host.is_empty() && !host.contains(['/', '?', '#', '@', ' ']));
        if !plain {
            problems.push(format!(
                "server.allowed_origins[{at}]: expected scheme://host[:port]"
            ));
        }
    }
    listed
}

/// The connection limits of the listeners.
pub(crate) fn connection_limits(server: &ServerSection) -> crate::listen::ConnectionLimits {
    crate::listen::ConnectionLimits {
        idle_timeout: server.idle_seconds.map_or(
            crate::listen::IDLE_TIMEOUT_DEFAULT,
            std::time::Duration::from_secs,
        ),
        connections_per_peer_max: server
            .connections_per_peer_max
            .unwrap_or(crate::listen::CONNECTIONS_PER_PEER_MAX_DEFAULT)
            .max(1),
    }
}

/// The listeners, with their TLS files.
pub(crate) fn listeners(server: &ServerSection, problems: &mut Vec<String>) -> Vec<ListenerPlan> {
    if server.listen.is_empty() {
        problems.push("server.listen: at least one address".to_owned());
    }
    let mut plans = Vec::new();
    for (index, listen) in server.listen.iter().enumerate() {
        let Ok(address) = listen.address.parse::<SocketAddr>() else {
            problems.push(format!(
                "server.listen[{index}].address: expected host:port"
            ));
            continue;
        };
        let tls = match (&listen.certificate, &listen.key) {
            (Some(certificate), Some(key)) => Some((certificate.clone(), key.clone())),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => {
                problems.push(format!(
                    "server.listen[{index}]: certificate and key together"
                ));
                None
            }
        };
        plans.push(ListenerPlan { address, tls });
    }
    plans
}

/// The transports' limits.
pub(crate) fn limits(server: &ServerSection) -> TransportLimits {
    let defaults = TransportLimits::default();
    let seconds =
        |value: Option<u64>, default: Duration| value.map_or(default, Duration::from_secs);
    TransportLimits {
        hello_timeout: seconds(server.hello_seconds, defaults.hello_timeout),
        send_timeout: seconds(server.send_seconds, defaults.send_timeout),
        message_bytes_max: server
            .message_bytes_max
            .unwrap_or(defaults.message_bytes_max),
        channel_messages_max: server
            .channel_messages_max
            .unwrap_or(defaults.channel_messages_max)
            .max(1),
        http_sessions_max: server
            .http_sessions_max
            .unwrap_or(defaults.http_sessions_max),
        http_idle: seconds(server.http_idle_seconds, defaults.http_idle),
    }
}

/// How the listeners work.
pub(crate) fn listen_settings(server: &ServerSection) -> ListenSettings {
    let defaults = ListenSettings::default();
    let seconds =
        |value: Option<u64>, default: Duration| value.map_or(default, Duration::from_secs);
    ListenSettings {
        connections_max: server
            .connections_max
            .unwrap_or(defaults.connections_max)
            .max(1),
        handshake_timeout: seconds(server.handshake_seconds, defaults.handshake_timeout),
        grace: seconds(server.shutdown_seconds, defaults.grace),
        drain_grace: seconds(server.drain_grace_seconds, defaults.drain_grace),
        keep_alive: defaults.keep_alive,
    }
}
