//! Typed alerts: the hub raises one when a budget that must hold breaks. P6 (samples lost) above
//! 0, P7 (duplicates that got through the committer) above 0, P13 (restart to resumed) above 5 s.
//! Each is logged on one line (`alert budget=.. value=.. limit=..`, with `dictationId` and `part`
//! where it has them), counted (`shruti_alerts_total{budget}`), and kept, bounded, for the
//! committer's pull as `{ "kind": "alert", … }`. Who is told is the host's to decide.
//!
//! A recogniser whose key is refused raises a [`RecogniserAlert`] too, with the same reason as
//! the metrics (`why = "auth"`) and the HTTP status: at its first refusal, then at most once a
//! minute while it goes on (with the count since the last), counted as
//! `shruti_alerts_total{budget="recogniserAuth"}`.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

/// The longest a restart may take to its first resumed frame before an alert, in milliseconds.
pub const RESTART_TO_RESUMED_MS_MAX: u64 = 5_000;
/// The most alerts kept for the committer; past it the oldest go.
const ALERTS_MAX: usize = 1_000;

/// The budget an alert is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Budget {
    /// P6: samples lost.
    SamplesLost,
    /// P7: duplicates that got through.
    DuplicatesPassed,
    /// P13: restart to resumed too slow.
    RestartSlow,
}

impl Budget {
    /// Its name: `P6`, `P7` or `P13`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Budget::SamplesLost => "P6",
            Budget::DuplicatesPassed => "P7",
            Budget::RestartSlow => "P13",
        }
    }

    /// The most it may be.
    #[must_use]
    pub const fn limit(self) -> u64 {
        match self {
            Budget::SamplesLost | Budget::DuplicatesPassed => 0,
            Budget::RestartSlow => RESTART_TO_RESUMED_MS_MAX,
        }
    }
}

/// One alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// The budget.
    pub budget: Budget,
    /// What it measured: samples, duplicates or milliseconds.
    pub value: u64,
    /// The dictation, when the alert is about one.
    pub dictation: Option<String>,
    /// The part, when the alert is about one.
    pub part: Option<u32>,
}

impl Alert {
    /// The alert as the committer's pull gives it.
    #[must_use]
    pub fn to_json(&self, site: Option<&str>) -> Value {
        json!({
            "kind": "alert", "budget": self.budget.name(), "value": self.value,
            "limit": self.budget.limit(), "dictationId": self.dictation, "part": self.part,
            "site": site,
        })
    }

    /// Writes its log line.
    pub fn log(&self) {
        let (budget, value, limit) = (self.budget.name(), self.value, self.budget.limit());
        let dictation = self.dictation.as_deref().unwrap_or("-");
        let part = self
            .part
            .map_or_else(|| "-".to_owned(), |part| part.to_string());
        crate::log::line(
            "alert",
            &[
                ("budget", &budget),
                ("value", &value),
                ("limit", &limit),
                ("dictationId", &dictation),
                ("part", &part),
            ],
        );
    }
}

/// The name a recogniser alert is counted under in `shruti_alerts_total{budget}`.
pub const RECOGNISER_AUTH: &str = "recogniserAuth";

/// A recogniser failing on its key: the provider refused it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecogniserAlert {
    /// The recogniser's name, from the config.
    pub recogniser: String,
    /// The reason, as the metrics name it: `auth`.
    pub why: &'static str,
    /// The HTTP status, when the refusal came as one.
    pub status: Option<u16>,
    /// Refusals since the last alert of this recogniser, this one included.
    pub count: u64,
}

impl RecogniserAlert {
    /// The alert as the committer's pull gives it.
    #[must_use]
    pub fn to_json(&self, site: Option<&str>) -> Value {
        json!({
            "kind": "alert", "budget": RECOGNISER_AUTH, "recogniser": self.recogniser,
            "why": self.why, "status": self.status, "count": self.count, "site": site,
        })
    }

    /// Writes its log line.
    pub fn log(&self) {
        let status = self
            .status
            .map_or_else(|| "-".to_owned(), |status| status.to_string());
        crate::log::line(
            "alert",
            &[
                ("budget", &RECOGNISER_AUTH),
                ("recogniser", &self.recogniser),
                ("why", &self.why),
                ("status", &status),
                ("count", &self.count),
            ],
        );
    }
}

/// The alerts not pulled yet.
#[derive(Debug, Default)]
pub struct Alerts {
    budgets: Mutex<VecDeque<Alert>>,
    recognisers: Mutex<VecDeque<RecogniserAlert>>,
}

impl Alerts {
    /// Keeps an alert; the oldest goes when full.
    pub fn keep(&self, alert: Alert) {
        keep_bounded(&self.budgets, alert);
    }

    /// Takes every alert, in the order they came.
    pub fn take(&self) -> Vec<Alert> {
        take_all(&self.budgets)
    }

    /// Keeps a recogniser alert; the oldest goes when full.
    pub fn keep_recogniser(&self, alert: RecogniserAlert) {
        keep_bounded(&self.recognisers, alert);
    }

    /// Takes every recogniser alert, in the order they came.
    pub fn take_recognisers(&self) -> Vec<RecogniserAlert> {
        take_all(&self.recognisers)
    }
}

/// Keeps `item`; the oldest goes when full.
fn keep_bounded<T>(kept: &Mutex<VecDeque<T>>, item: T) {
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= ALERTS_MAX {
        let _oldest = kept.pop_front();
    }
    kept.push_back(item);
}

/// Takes everything kept, in the order it came.
fn take_all<T>(kept: &Mutex<VecDeque<T>>) -> Vec<T> {
    kept.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
        .collect()
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    // covers: REQ-NADI-006
    #[test]
    fn an_alert_names_its_budget_and_limit_and_is_bounded() {
        let alert = Alert {
            budget: Budget::SamplesLost,
            value: 1_600,
            dictation: Some("d-1".to_owned()),
            part: Some(3),
        };
        let value = alert.to_json(Some("north"));
        assert_eq!(value["kind"], "alert");
        assert_eq!(value["budget"], "P6");
        assert_eq!(value["limit"], 0);
        assert_eq!(value["part"], 3);
        assert_eq!(Budget::RestartSlow.limit(), 5_000);
        let alerts = Alerts::default();
        for _ in 0..=ALERTS_MAX {
            alerts.keep(alert.clone());
        }
        assert_eq!(alerts.take().len(), ALERTS_MAX);
        assert!(alerts.take().is_empty());
    }

    // covers: REQ-FAIL-007
    #[test]
    fn a_recogniser_failing_on_its_key_is_an_alert_with_the_reason_and_status() {
        let alert = RecogniserAlert {
            recogniser: "scribe".to_owned(),
            why: "auth",
            status: Some(401),
            count: 3,
        };
        let value = alert.to_json(Some("north"));
        assert_eq!(value["kind"], "alert");
        assert_eq!(value["budget"], RECOGNISER_AUTH);
        assert_eq!(value["recogniser"], "scribe");
        assert_eq!(value["why"], "auth");
        assert_eq!(value["status"], 401);
        assert_eq!(value["count"], 3);
        assert_eq!(value["site"], "north");
        let shown = value.to_string();
        assert!(
            !shown.contains("key") && !shown.contains("Bearer"),
            "{shown}"
        );
        let alerts = Alerts::default();
        alerts.keep_recogniser(alert.clone());
        assert!(alerts.take().is_empty(), "apart from the budgets' alerts");
        assert_eq!(alerts.take_recognisers(), [alert]);
        assert!(alerts.take_recognisers().is_empty());
    }
}
