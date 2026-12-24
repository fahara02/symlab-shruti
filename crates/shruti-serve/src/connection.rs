//! What one connection is doing, so the listener can close one that does nothing and bound how
//! many one peer holds. A request is under way from the moment it arrives until its response's
//! body is done or dropped (a stream of server-sent events, a long poll, a gRPC stream), and a
//! WebSocket for as long as the socket lives (on HTTP/2 it is a stream of the connection). A
//! connection with nothing under way for the idle time is closed; HTTP/2 pings do not count.

use std::collections::HashMap;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use hyper::body::{Body as HttpBody, Frame, SizeHint};

/// What one connection has under way, and since when it has had nothing.
#[derive(Debug)]
pub struct Activity {
    under_way: AtomicUsize,
    quiet_since: Mutex<Instant>,
}

impl Activity {
    /// A new connection: nothing under way, quiet from now.
    #[must_use]
    pub fn new() -> Arc<Activity> {
        Arc::new(Activity {
            under_way: AtomicUsize::new(0),
            quiet_since: Mutex::new(Instant::now()),
        })
    }

    /// How long the connection may still stay quiet; `None` while something is under way.
    fn quiet_left(&self, idle: Duration) -> Option<Duration> {
        if self.under_way.load(Ordering::Acquire) > 0 {
            return None;
        }
        let since = lock(&self.quiet_since).elapsed();
        Some(idle.saturating_sub(since))
    }
}

/// Something under way on a connection, while it is held.
#[derive(Debug)]
pub struct Busy(Arc<Activity>);

impl Busy {
    /// Notes something under way on the connection.
    #[must_use]
    pub fn begin(activity: &Arc<Activity>) -> Busy {
        let _before = activity.under_way.fetch_add(1, Ordering::AcqRel);
        Busy(Arc::clone(activity))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let before = self.0.under_way.fetch_sub(1, Ordering::AcqRel);
        if before <= 1 {
            *lock(&self.0.quiet_since) = Instant::now();
        }
    }
}

/// The connection of a request, in its extensions, so a WebSocket can keep it busy.
#[derive(Clone, Debug)]
pub struct ConnectionActivity(pub Arc<Activity>);

/// Completes once the connection had nothing under way for `idle`; never with an idle time of 0.
pub async fn quiet_for(activity: &Activity, idle: Duration) {
    if idle.is_zero() {
        return std::future::pending().await;
    }
    loop {
        match activity.quiet_left(idle) {
            Some(left) if left.is_zero() => return,
            Some(left) => tokio::time::sleep(left).await,
            None => tokio::time::sleep(idle).await,
        }
    }
}

/// A response body that keeps its request under way until it is done or dropped.
pub struct Held {
    body: Body,
    _busy: Busy,
}

impl Held {
    /// The body of a response, holding its request's mark.
    pub fn body(body: Body, busy: Busy) -> Body {
        Body::new(Held { body, _busy: busy })
    }
}

impl HttpBody for Held {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.get_mut().body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Connections open per peer address.
#[derive(Debug, Default)]
pub struct Peers(Mutex<HashMap<IpAddr, usize>>);

/// One connection of a peer, while it is held.
#[derive(Debug)]
pub struct PeerSlot {
    peers: Arc<Peers>,
    address: IpAddr,
}

impl Peers {
    /// A slot for one more connection of this peer, if it holds fewer than `most`.
    #[must_use]
    pub fn take(peers: &Arc<Peers>, address: IpAddr, most: usize) -> Option<PeerSlot> {
        let mut table = lock(&peers.0);
        let open = table.entry(address).or_insert(0);
        if *open >= most {
            return None;
        }
        *open = open.saturating_add(1);
        Some(PeerSlot {
            peers: Arc::clone(peers),
            address,
        })
    }

    /// Connections this peer holds now.
    #[must_use]
    pub fn open(&self, address: IpAddr) -> usize {
        lock(&self.0).get(&address).copied().unwrap_or(0)
    }
}

impl Drop for PeerSlot {
    fn drop(&mut self) {
        let mut table = lock(&self.peers.0);
        let left = table
            .get(&self.address)
            .map_or(0, |open| open.saturating_sub(1));
        if left == 0 {
            let _gone = table.remove(&self.address);
        } else {
            let _before = table.insert(self.address, left);
        }
    }
}

/// Locks a counter for a moment; every change under it is one call on a value or a map.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-024
    #[test]
    fn a_peer_holds_at_most_its_share_and_gets_it_back() {
        let peers = Arc::new(Peers::default());
        let address: IpAddr = "192.0.2.7".parse().unwrap();
        let first = Peers::take(&peers, address, 2).unwrap();
        let second = Peers::take(&peers, address, 2).unwrap();
        assert!(Peers::take(&peers, address, 2).is_none());
        let other: IpAddr = "192.0.2.8".parse().unwrap();
        assert!(Peers::take(&peers, other, 2).is_some());
        drop(first);
        assert_eq!(peers.open(address), 1);
        drop(second);
        assert_eq!(peers.open(address), 0);
    }

    // covers: REQ-SERVE-023
    #[test]
    fn a_connection_is_quiet_only_with_nothing_under_way() {
        let activity = Activity::new();
        let idle = Duration::from_secs(60);
        assert!(activity.quiet_left(idle).is_some());
        let busy = Busy::begin(&activity);
        let again = Busy::begin(&activity);
        assert_eq!(activity.quiet_left(idle), None);
        drop(busy);
        assert_eq!(activity.quiet_left(idle), None);
        drop(again);
        assert!(activity.quiet_left(idle).unwrap() > Duration::from_secs(59));
    }
}
