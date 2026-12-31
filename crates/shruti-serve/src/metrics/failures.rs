//! Why recognisers fail, told apart: each failure's reason (`auth`, `quota`, `tls`, `rejected`,
//! `unavailable`, …) and HTTP status counted by recogniser, one log line per recogniser and
//! reason (the first at once, then at most one a minute with the count since the last), and the
//! reason the engine's `hearingFailed` fault is counted under.
//!
//! A log line holds the recogniser's name (from the config), the reason, the status, the wait
//! the provider asked for and a count: never a key, a header, an address, sound or text.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use shruti_core::WishFailed;
use shruti_hear::HearFailure;

/// The least time between two log lines of one recogniser and reason.
pub(crate) const LOG_EVERY: Duration = Duration::from_secs(60);
/// Recognisers and reasons remembered for the log at most; past it the oldest knowledge goes.
const LOG_KEPT_MAX: usize = 1_024;
/// Reasons waiting for the engine's fault, per dictation and recogniser, at most.
const DETAILS_MAX: usize = 32;
/// Dictations and recognisers with reasons waiting, at most.
const DETAILED_MAX: usize = 4_096;

/// The reason of a failure, as a metric label and a log field.
pub(crate) const fn why_of(failure: HearFailure) -> &'static str {
    match failure {
        HearFailure::EmptyClip => "emptyClip",
        HearFailure::Refused => "refused",
        HearFailure::Unavailable => "unavailable",
        HearFailure::TimedOut => "timedOut",
        HearFailure::Crashed => "crashed",
        HearFailure::Broken => "broken",
        HearFailure::Error => "error",
        HearFailure::BudgetSpent => "budgetSpent",
        HearFailure::Auth { .. } => "auth",
        HearFailure::Quota { .. } => "quota",
        HearFailure::Tls => "tls",
        HearFailure::Rejected { .. } => "rejected",
        _ => "other",
    }
}

/// The outcome a failure is counted under in `shruti_hearings_total`: the failure's own name,
/// a refusal by the provider (key, quota, request) as `refused`, a failed TLS handshake as
/// `unavailable`.
pub(crate) const fn outcome_of(failure: HearFailure) -> &'static str {
    match failure {
        HearFailure::Auth { .. } | HearFailure::Quota { .. } | HearFailure::Rejected { .. } => {
            "refused"
        }
        HearFailure::Tls => "unavailable",
        HearFailure::EmptyClip
        | HearFailure::Refused
        | HearFailure::Unavailable
        | HearFailure::TimedOut
        | HearFailure::Crashed
        | HearFailure::Broken
        | HearFailure::Error
        | HearFailure::BudgetSpent
        | _ => why_of(failure),
    }
}

/// Whether a failure's reason says more than the engine's own (`refused`, `unavailable`,
/// `error`), so the engine's `hearingFailed` fault is counted under it.
pub(crate) const fn is_detailed(failure: HearFailure) -> bool {
    matches!(
        failure,
        HearFailure::Auth { .. }
            | HearFailure::Quota { .. }
            | HearFailure::Tls
            | HearFailure::Rejected { .. }
    )
}

/// Whether a failure is the hub's own doing (an empty clip, the budget spent), not the
/// recogniser's: it is counted but not logged.
pub(crate) const fn is_hubs_own(failure: HearFailure) -> bool {
    matches!(failure, HearFailure::EmptyClip | HearFailure::BudgetSpent)
}

/// One log line due: what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Due {
    /// The recogniser's name.
    pub(crate) recogniser: String,
    /// The failure (its reason, status and wait).
    pub(crate) failure: HearFailure,
    /// Failures of this recogniser and reason since the last line, this one included.
    pub(crate) count: u64,
}

impl Due {
    /// The line's fields, without the event name.
    pub(crate) fn fields(&self) -> Vec<(&'static str, String)> {
        let status = self
            .failure
            .status()
            .map_or_else(|| "-".to_owned(), |status| status.to_string());
        let mut fields = vec![
            ("recogniser", self.recogniser.clone()),
            ("why", why_of(self.failure).to_owned()),
            ("status", status),
            ("count", self.count.to_string()),
        ];
        if let Some(seconds) = self.failure.retry_after_s() {
            fields.push(("retry_after_s", seconds.to_string()));
        }
        fields
    }

    /// The line's text: `shruti-server: recogniser-failing recogniser=.. why=.. status=..
    /// count=..`.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        let fields = self.fields();
        let shown: Vec<(&str, &dyn std::fmt::Display)> = fields
            .iter()
            .map(|(name, value)| -> (&str, &dyn std::fmt::Display) { (*name, value) })
            .collect();
        crate::log::text(LOG_EVENT, &shown)
    }

    /// Writes the line.
    pub(crate) fn log(&self) {
        let fields = self.fields();
        let shown: Vec<(&str, &dyn std::fmt::Display)> = fields
            .iter()
            .map(|(name, value)| -> (&str, &dyn std::fmt::Display) { (*name, value) })
            .collect();
        crate::log::line(LOG_EVENT, &shown);
    }
}

/// The event of a log line of a failing recogniser.
const LOG_EVENT: &str = "recogniser-failing";

/// When a recogniser and reason was last logged, and the failures since.
#[derive(Clone, Copy, Debug)]
struct Tally {
    logged: Instant,
    since: u64,
}

/// The log's memory: per recogniser and reason, when it was last logged.
#[derive(Debug, Default)]
pub(crate) struct FailureLog {
    tallies: HashMap<(String, &'static str), Tally>,
}

impl FailureLog {
    /// Notes a failure at `now`: the line due, if one is (the first of this recogniser and
    /// reason, or the first a minute after the last line).
    pub(crate) fn note(
        &mut self,
        recogniser: &str,
        failure: HearFailure,
        now: Instant,
    ) -> Option<Due> {
        let key = (recogniser.to_owned(), why_of(failure));
        if self.tallies.len() >= LOG_KEPT_MAX && !self.tallies.contains_key(&key) {
            self.tallies.clear();
        }
        let due = |count| Due {
            recogniser: recogniser.to_owned(),
            failure,
            count,
        };
        match self.tallies.get_mut(&key) {
            None => {
                let _none = self.tallies.insert(
                    key,
                    Tally {
                        logged: now,
                        since: 0,
                    },
                );
                Some(due(1))
            }
            Some(tally) => {
                tally.since = tally.since.saturating_add(1);
                if now.saturating_duration_since(tally.logged) < LOG_EVERY {
                    return None;
                }
                let count = tally.since;
                *tally = Tally {
                    logged: now,
                    since: 0,
                };
                Some(due(count))
            }
        }
    }
}

/// The reasons of record-path failures waiting for the engine's `hearingFailed` fault, by
/// dictation and recogniser, oldest first, each with the engine's name for it.
#[derive(Debug, Default)]
pub(crate) struct Details {
    waiting: HashMap<(String, String), VecDeque<(&'static str, &'static str)>>,
}

impl Details {
    /// Keeps the reason of a failure heard for `dictation` by `recogniser`, when it says more
    /// than the engine's.
    pub(crate) fn keep(&mut self, dictation: &str, recogniser: &str, failure: HearFailure) {
        if !is_detailed(failure) {
            return;
        }
        if self.waiting.len() >= DETAILED_MAX {
            self.waiting.clear();
        }
        let engine = match failure.wish_failed() {
            WishFailed::Refused => "refused",
            WishFailed::Unavailable => "unavailable",
            WishFailed::Error => "error",
        };
        let queue = self
            .waiting
            .entry((dictation.to_owned(), recogniser.to_owned()))
            .or_default();
        if queue.len() >= DETAILS_MAX {
            let _oldest = queue.pop_front();
        }
        queue.push_back((engine, why_of(failure)));
    }

    /// The reason to count the engine's fault (`engine` is its own name for it) under: the
    /// oldest kept for the dictation and recogniser with the same engine name, else `engine`.
    pub(crate) fn take(&mut self, dictation: &str, recogniser: &str, engine: &str) -> String {
        let key = (dictation.to_owned(), recogniser.to_owned());
        let Some(queue) = self.waiting.get_mut(&key) else {
            return engine.to_owned();
        };
        let found = queue.iter().position(|(name, _why)| *name == engine);
        let why = found
            .and_then(|at| queue.remove(at))
            .map(|(_name, why)| why);
        if queue.is_empty() {
            let _gone = self.waiting.remove(&key);
        }
        why.map_or_else(|| engine.to_owned(), str::to_owned)
    }
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    const AUTH: HearFailure = HearFailure::Auth { status: Some(401) };

    // covers: REQ-FAIL-006
    #[test]
    fn one_line_per_recogniser_and_reason_then_one_a_minute_with_the_count() {
        let mut log = FailureLog::default();
        let start = Instant::now();
        let first = log.note("scribe", AUTH, start).unwrap();
        assert_eq!(first.count, 1);
        let tls = log.note("scribe", HearFailure::Tls, start).unwrap();
        assert_eq!(tls.count, 1, "another reason has a line of its own");
        let other = log.note("deepgram", AUTH, start).unwrap();
        assert_eq!(other.recogniser, "deepgram");
        for second in 1..=59 {
            let at = start.checked_add(Duration::from_secs(second)).unwrap();
            assert_eq!(log.note("scribe", AUTH, at), None, "{second}");
        }
        let minute = start.checked_add(LOG_EVERY).unwrap();
        let next = log.note("scribe", AUTH, minute).unwrap();
        assert_eq!(
            next.count, 60,
            "the line counts every failure since the last"
        );
        assert_eq!(log.note("scribe", AUTH, minute), None);
        let fields = next.fields();
        let shown: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        assert_eq!(
            shown,
            ["recogniser=scribe", "why=auth", "status=401", "count=60"]
        );
        let quota = HearFailure::Quota {
            status: Some(429),
            retry_after_s: Some(30),
        };
        let line = log.note("scribe", quota, start).unwrap().fields();
        assert!(line.contains(&("retry_after_s", "30".to_owned())));
        assert!(line.contains(&("why", "quota".to_owned())));
    }

    /// A server on this computer that refuses every key with 401, a challenge and a body; its
    /// address and port.
    fn refusing_the_key() -> (String, String) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let port = listener.local_addr().unwrap().port().to_string();
        let _server = std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                refuse(stream);
            }
        });
        (address, port)
    }

    /// Reads one request whole and refuses it.
    fn refuse(mut stream: std::net::TcpStream) {
        use std::io::{BufRead, Read, Write};
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut length = 0_usize;
        let mut line = String::from("start");
        while !line.trim_end().is_empty() {
            line.clear();
            let _read = reader.read_line(&mut line);
            let lower = line.trim_end().to_lowercase();
            if lower == "expect: 100-continue" {
                let _written = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            }
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0_u8; length];
        let _read = reader.read_exact(&mut body);
        let reply = "HTTP/1.1 401 No\r\nWWW-Authenticate: Bearer realm=\"hidden-realm\"\r\n\
                     Content-Length: 30\r\nConnection: close\r\n\r\n\
                     {\"detail\":\"invalid_api_key\"}..";
        let _written = stream.write_all(reply.as_bytes());
    }

    // covers: REQ-FAIL-006
    #[test]
    fn a_line_from_a_refused_key_holds_no_key_header_address_or_sound() {
        let (address, port) = refusing_the_key();
        let key = shruti_hear::Secret::new("sk-very-secret-key".to_owned()).unwrap();
        let settings = shruti_setu::providers::ScribeSettings::new(key)
            .with_address(&address)
            .unwrap();
        let mut provider = shruti_setu::providers::ScribeProvider::new(settings);
        let sound = vec![321_i16; 16_000];
        let request = shruti_hear::Request::new(
            &sound,
            shruti_core::SampleRate(16_000),
            "en",
            shruti_core::DurationMs(5_000),
        );
        let failure = shruti_hear::Recognise::hear(&mut provider, &request).unwrap_err();
        assert_eq!(failure, AUTH);
        let mut log = FailureLog::default();
        let line = log.note("scribe", failure, Instant::now()).unwrap().text();
        assert_eq!(
            line,
            "shruti-server: recogniser-failing recogniser=scribe why=auth status=401 count=1"
        );
        for secret in [
            "sk-very-secret",
            "xi-api-key",
            "hidden-realm",
            "invalid_api_key",
            "321",
        ] {
            assert!(!line.contains(secret), "{line}");
        }
        assert!(
            !line.contains("127.0.0.1") && !line.contains(&port),
            "{line}"
        );
    }

    // covers: REQ-FAIL-005
    #[test]
    fn the_engine_fault_is_counted_under_the_reason_kept_for_it() {
        let mut details = Details::default();
        details.keep("d-1", "scribe", AUTH);
        details.keep("d-1", "scribe", HearFailure::Unavailable);
        details.keep("d-1", "scribe", HearFailure::Tls);
        assert_eq!(details.take("d-1", "scribe", "unavailable"), "tls");
        assert_eq!(details.take("d-1", "scribe", "refused"), "auth");
        assert_eq!(details.take("d-1", "scribe", "refused"), "refused");
        assert_eq!(details.take("d-2", "scribe", "error"), "error");
        assert_eq!(outcome_of(AUTH), "refused");
        assert_eq!(outcome_of(HearFailure::Tls), "unavailable");
        assert_eq!(outcome_of(HearFailure::TimedOut), "timedOut");
        assert_eq!(why_of(HearFailure::Rejected { status: 400 }), "rejected");
    }
}
