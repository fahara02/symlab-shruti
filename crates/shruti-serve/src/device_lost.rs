//! Parts a client lost on its own device before the hub had them: a browser whose device journal
//! can no longer open the sound it kept (its key was lost when the site's data was cleared, say)
//! tells the hub with a `lostOnDevice` command, one per run of parts:
//!
//! ```json
//! { "kind": "command", "ask": 7, "command": { "kind": "lostOnDevice", "part": 3, "last": 5,
//!   "why": "keyLost", "bytes": 48200 } }
//! ```
//!
//! The hub answers it itself (`taken`; `notAllowed` for a session that is not the speaker) and
//! keeps the report, bounded, for the committer's pull, where it comes once as
//! `{ "kind": "lostOnDevice", "dictationId", "tenant", "onBehalfOf", "part", "last", "why",
//! "bytes" }`. The engine never sees the command: those parts never arrive, so the core reports
//! them `missing` as for any part that never came, once a later part or the stop is known.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value};
use shruti_core::Answer;
use shruti_json::reader::JsonProblem;
use shruti_server::{Role, ServerMessage};

use crate::link::Link;
use crate::served::Served;

/// Why a client lost parts: `keyLost` (no key opens the kept sound) or `evicted` (the browser
/// removed it).
pub const WHYS: [&str; 2] = ["keyLost", "evicted"];
/// The most parts one report names.
pub const RUN_PARTS_MAX: u32 = 100_000;
/// The most reports kept for the committer; past it the oldest go.
const REPORTS_MAX: usize = 10_000;

/// A run of parts a client lost on its device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostOnDevice {
    /// The first part of the run.
    pub part: u32,
    /// Its last part; the same as `part` for one part.
    pub last: u32,
    /// Why (one of [`WHYS`]).
    pub why: String,
    /// How many bytes of kept sound went with them, as the client counted them.
    pub bytes: u64,
}

/// A report kept for the committer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The dictation.
    pub dictation: String,
    /// Its owner when the report came (`Caller::accountable`), if known.
    pub owner: Option<String>,
    /// What was lost.
    pub lost: LostOnDevice,
}

/// The reports not pulled yet.
#[derive(Debug, Default)]
pub struct Reports(Mutex<VecDeque<Report>>);

impl Reports {
    /// Keeps a report; the oldest goes when full.
    pub fn keep(&self, report: Report) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= REPORTS_MAX {
            let _oldest = kept.pop_front();
        }
        kept.push_back(report);
    }

    /// Takes the reports `wanted` picks, in the order they came; the others stay.
    pub fn take(&self, wanted: impl Fn(&Report) -> bool) -> Vec<Report> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (taken, left): (VecDeque<Report>, VecDeque<Report>) = kept.drain(..).partition(&wanted);
        *kept = left;
        taken.into()
    }
}

/// Reads a client's text message as a `lostOnDevice` command: `None` when it is not one, else
/// its `ask` and report, or where it does not fit.
#[must_use]
pub fn read(text: &str) -> Option<Result<(u64, LostOnDevice), JsonProblem>> {
    if !text.contains("lostOnDevice") {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    let message = value.as_object()?;
    let command = message.get("command")?.as_object()?;
    if message.get("kind")?.as_str()? != "command"
        || command.get("kind")?.as_str()? != "lostOnDevice"
    {
        return None;
    }
    Some(read_command(message, command))
}

/// The `ask` and the report of a `lostOnDevice` command.
fn read_command(
    message: &Map<String, Value>,
    command: &Map<String, Value>,
) -> Result<(u64, LostOnDevice), JsonProblem> {
    only(message, &["kind", "ask", "command"], "message")?;
    let ask = message
        .get("ask")
        .and_then(Value::as_u64)
        .ok_or_else(|| JsonProblem::new("message.ask", "expected a whole number"))?;
    only(
        command,
        &["kind", "part", "last", "why", "bytes"],
        "message.command",
    )?;
    let part = part_of(command, "part")?;
    let last = part_of(command, "last")?;
    let run = last.checked_sub(part).ok_or_else(|| {
        JsonProblem::new("message.command.last", "expected a part at or after part")
    })?;
    if run >= RUN_PARTS_MAX {
        let problem = "expected at most 100000 parts in one report";
        return Err(JsonProblem::new("message.command.last", problem));
    }
    let why = command
        .get("why")
        .and_then(Value::as_str)
        .filter(|why| WHYS.contains(why))
        .ok_or_else(|| JsonProblem::new("message.command.why", "expected keyLost or evicted"))?;
    let lost = LostOnDevice {
        part,
        last,
        why: why.to_owned(),
        bytes: bytes_of(command)?,
    };
    Ok((ask, lost))
}

/// An object with only these keys; another is named.
fn only(object: &Map<String, Value>, known: &[&str], path: &str) -> Result<(), JsonProblem> {
    match object.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(JsonProblem::new(&format!("{path}.{key}"), "unknown key")),
        None => Ok(()),
    }
}

/// The command's `bytes`, 0 when it has none.
fn bytes_of(command: &Map<String, Value>) -> Result<u64, JsonProblem> {
    match command.get("bytes") {
        None | Some(Value::Null) => Ok(0),
        Some(value) => value
            .as_u64()
            .ok_or_else(|| JsonProblem::new("message.command.bytes", "expected a whole number")),
    }
}

/// A part number of the command.
fn part_of(command: &Map<String, Value>, key: &str) -> Result<u32, JsonProblem> {
    command
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|part| u32::try_from(part).ok())
        .ok_or_else(|| {
            let path = format!("message.command.{key}");
            JsonProblem::new(&path, "expected a part number, 0 to 4294967295")
        })
}

/// Takes a report from a session: kept when the session is its dictation's speaker, and
/// answered `taken`; any other session is answered `notAllowed` and nothing is kept.
#[must_use]
pub fn take(served: &Served, link: &Link, ask: u64, lost: LostOnDevice) -> ServerMessage {
    let Some(session) = link
        .session()
        .filter(|session| session.role() == Role::Speaker)
    else {
        return ServerMessage::NotAllowed { ask };
    };
    let dictation = session.dictation();
    let owner = served.hub.status(dictation).and_then(|status| status.owner);
    served.device_lost.keep(Report {
        dictation: dictation.as_str().to_owned(),
        owner,
        lost,
    });
    ServerMessage::Answer {
        ask,
        answer: Answer::Taken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-054
    #[test]
    fn a_lost_on_device_report_is_read_and_a_bad_one_is_named() {
        let message = |command: Value| {
            serde_json::json!({ "kind": "command", "ask": 7, "command": command }).to_string()
        };
        let lost = |part: u32, last: u32, why: &str| {
            let mut command = serde_json::json!({ "kind": "lostOnDevice", "why": why });
            command["part"] = Value::from(part);
            command["last"] = Value::from(last);
            command
        };
        let mut good = lost(3, 5, "keyLost");
        good["bytes"] = Value::from(48_200);
        let expected = LostOnDevice {
            part: 3,
            last: 5,
            why: "keyLost".to_owned(),
            bytes: 48_200,
        };
        assert_eq!(
            read(&message(good)).map(Result::ok),
            Some(Some((7, expected)))
        );
        let cut = message(serde_json::json!({ "kind": "cut", "part": 0 }));
        assert!(read(&cut).is_none(), "another command is not this one");
        let named = |command: Value| {
            read(&message(command))
                .and_then(Result::err)
                .map(|problem| problem.path)
        };
        let path = |text: &str| Some(text.to_owned());
        assert_eq!(named(lost(5, 3, "keyLost")), path("message.command.last"));
        assert_eq!(named(lost(0, 0, "other")), path("message.command.why"));
        let mut extra = lost(0, 0, "evicted");
        extra["x"] = Value::from(1);
        assert_eq!(named(extra), path("message.command.x"));
        assert_eq!(
            named(lost(0, 200_000, "keyLost")),
            path("message.command.last")
        );
    }

    // covers: REQ-SERVE-054
    #[test]
    fn reports_are_bounded_and_taken_once() {
        let reports = Reports::default();
        let report = |dictation: &str, part: u32| Report {
            dictation: dictation.to_owned(),
            owner: None,
            lost: LostOnDevice {
                part,
                last: part,
                why: "keyLost".to_owned(),
                bytes: 0,
            },
        };
        for part in 0..10_005_u32 {
            reports.keep(report("d", part));
        }
        reports.keep(report("e", 0));
        let taken = reports.take(|report| report.dictation == "e");
        assert_eq!(taken.len(), 1);
        let rest = reports.take(|_report| true);
        assert_eq!(rest.len(), REPORTS_MAX - 1, "the oldest went to make room");
        assert_eq!(rest.first().map(|report| report.lost.part), Some(6));
        assert!(reports.take(|_report| true).is_empty(), "taken once");
    }
}
