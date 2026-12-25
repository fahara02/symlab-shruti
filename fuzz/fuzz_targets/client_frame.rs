//! What a client sends the server before any session logic: a JSON text message
//! (`read_client_frame`), a binary sound message (`read_binary_sound`), and the request headers
//! the server reads (bearer token, host, origin) and a dictation id in a path. Typed problems,
//! never a panic.
//!
//! Input: one byte that chooses the reader, then its bytes.
#![no_main]

use axum::http::{HeaderMap, HeaderValue, Uri, header};
use libfuzzer_sys::fuzz_target;
use shruti_serve::guard::{is_loopback_host, origin_allowed, request_host};
use shruti_serve::json::{read_binary_sound, read_client_frame};
use shruti_serve::served::bearer;
use shruti_server::DictationId;

/// Reads the bytes as request headers.
fn headers(bytes: &[u8]) {
    let mut headers = HeaderMap::new();
    let mut parts = bytes.split(|byte| *byte == b'\n');
    let names = [
        header::AUTHORIZATION,
        header::SEC_WEBSOCKET_PROTOCOL,
        header::HOST,
        header::ORIGIN,
    ];
    for name in names {
        if let Some(Ok(value)) = parts.next().map(HeaderValue::from_bytes) {
            let _old = headers.insert(name, value);
        }
    }
    let _token = bearer(&headers);
    let uri = parts
        .next()
        .and_then(|text| std::str::from_utf8(text).ok())
        .and_then(|text| text.parse::<Uri>().ok())
        .unwrap_or_default();
    let host = request_host(&headers, &uri);
    if let Some(host) = host {
        let _local = is_loopback_host(host);
    }
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if let Some(origin) = origin {
        let _allowed = origin_allowed(origin, host, &["https://example.org".to_owned()]);
    }
}

fuzz_target!(|bytes: &[u8]| {
    let Some((choice, rest)) = bytes.split_first() else {
        return;
    };
    match choice % 4 {
        0 => {
            if let Ok(text) = std::str::from_utf8(rest) {
                let _frame = read_client_frame(text);
            }
        }
        1 => {
            let _sound = read_binary_sound(rest);
        }
        2 => headers(rest),
        _ => {
            if let Ok(text) = std::str::from_utf8(rest) {
                if let Some(id) = DictationId::parse(text) {
                    assert_eq!(id.as_str(), text, "an id reads as itself");
                }
            }
        }
    }
});
