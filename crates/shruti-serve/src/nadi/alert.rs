//! Typed alerts: the hub raises one when a budget that must hold breaks. P6 (samples lost) above
//! 0, P7 (duplicates that got through the committer) above 0, P13 (restart to resumed) above 5 s.
//! Each is logged on one line (`alert budget=.. value=.. limit=..`, with `dictationId` and `part`
//! where it has them), counted (`shruti_alerts_total{budget}`), and kept, bounded, for the
//! committer's pull as `{ "kind": "alert", … }`. Who is told is the host's to decide.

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

/// The alerts not pulled yet.
#[derive(Debug, Default)]
pub struct Alerts(Mutex<VecDeque<Alert>>);

impl Alerts {
    /// Keeps an alert; the oldest goes when full.
    pub fn keep(&self, alert: Alert) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= ALERTS_MAX {
            let _oldest = kept.pop_front();
        }
        kept.push_back(alert);
    }

    /// Takes every alert, in the order they came.
    pub fn take(&self) -> Vec<Alert> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.drain(..).collect()
    }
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
}
