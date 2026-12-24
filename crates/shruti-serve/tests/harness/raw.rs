//! Raw HTTP/1.1 over TCP, for the tests that must hold, starve or drop a connection by hand.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

/// A request's head: method, path, `Host`, a bearer token when given, and the body's length.
pub fn head(method: &str, path: &str, host: &str, bearer: Option<&str>, body: usize) -> String {
    let mut head = format!("{method} {path} HTTP/1.1\r\nhost: {host}\r\n");
    if let Some(bearer) = bearer {
        head.push_str(&format!("authorization: Bearer {bearer}\r\n"));
    }
    if body > 0 {
        head.push_str(&format!(
            "content-type: application/json\r\ncontent-length: {body}\r\n"
        ));
    }
    head.push_str("\r\n");
    head
}

/// Connects and sends one request; the connection.
pub async fn send(address: SocketAddr, head: &str, body: &[u8]) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
    stream
}

/// Reads a response's head: its status, and what came after the head so far.
pub async fn read_head(stream: &mut TcpStream) -> (u16, String) {
    let mut seen = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buffer))
            .await
            .expect("a response in time")
            .unwrap();
        assert!(read > 0, "the connection closed before a response");
        seen.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&seen).to_string();
        if let Some((head, rest)) = text.split_once("\r\n\r\n") {
            let status = head.split(' ').nth(1).unwrap().parse().unwrap();
            return (status, rest.to_owned());
        }
    }
}

/// Reads until the stream ends; whether it did within `wait`.
pub async fn ends_within(stream: &mut TcpStream, wait: Duration) -> bool {
    let mut buffer = [0_u8; 4096];
    let reading = async {
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
        }
    };
    tokio::time::timeout(wait, reading).await.is_ok()
}

/// Reads what comes within `wait`, as text; and whether the stream ended.
pub async fn read_for(stream: &mut TcpStream, wait: Duration) -> (String, bool) {
    let mut seen = Vec::new();
    let mut buffer = [0_u8; 4096];
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let read = tokio::time::timeout_at(deadline, stream.read(&mut buffer)).await;
        match read {
            Err(_late) => return (String::from_utf8_lossy(&seen).to_string(), false),
            Ok(Ok(0) | Err(_)) => return (String::from_utf8_lossy(&seen).to_string(), true),
            Ok(Ok(read)) => seen.extend_from_slice(&buffer[..read]),
        }
    }
}
