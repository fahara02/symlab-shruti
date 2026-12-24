//! The hub's ticker: sends due ticks to every dictation at its next deadline, ends dictations
//! that waited too long for a client, and drops idle HTTP sessions. It sleeps until the hub's
//! next deadline (at most a second), or until a command rings its bell; the hub's calls run on
//! the blocking pool.

use std::sync::Arc;
use std::time::Duration;

use shruti_server::SharedClock;

use crate::served::Served;

/// The longest sleep: a deadline made by a command is seen at the latest after this.
const SLEEP_MAX: Duration = Duration::from_secs(1);
/// The shortest time between two rounds, so a stream of sound frames cannot keep it busy.
const ROUND_MIN: Duration = Duration::from_millis(10);

/// Runs until the server shuts down. The one endless loop of the server, ended by shutdown.
pub async fn run(served: Arc<Served>, clock: SharedClock) {
    let mut shutdown = served.shutdown.clone();
    loop {
        let hub = served.hub.clone();
        let next = tokio::task::spawn_blocking(move || {
            hub.tick();
            hub.next_deadline()
        })
        .await
        .ok()
        .flatten();
        served.sessions.sweep();
        let wait = next.map_or(SLEEP_MAX, |deadline| {
            let left_ms = deadline.0.saturating_sub(clock.now().0);
            Duration::from_millis(left_ms).min(SLEEP_MAX)
        });
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = served.ticker.notified() => {}
            () = crate::pump::stopping(&mut shutdown) => return,
        }
        tokio::time::sleep(ROUND_MIN).await;
    }
}
