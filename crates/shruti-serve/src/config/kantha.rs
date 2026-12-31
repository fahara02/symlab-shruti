//! `[kantha]`: speaker turns on a dictation's parts and words, with Kantha (`docs/server.md`).
//! The section turns them on; without it no `speakers` message is ever sent. Kantha's resolver
//! merges the host's part labels, the recognisers' own speaker turns (`diarize` on a recogniser)
//! and, with `command`, its supervised sidecar's clustering. A hub built without the cargo
//! feature `kantha` refuses the section.
//!
//! ```toml
//! [kantha]
//! command = "/usr/local/bin/kantha-sidecar"   # optional: the sidecar; left out, none
//! arguments = []                              # its arguments
//! budget_ms = 2000                            # one part's diarization, 100 to 30000
//! queue_max = 4                               # parts waiting for the sidecar, 1 to 64
//! join_gap_ms = 0                             # one speaker's turns this close become one
//! ```

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

/// A part's diarization budget by default.
pub const BUDGET_MS_DEFAULT: u64 = 2_000;
/// Parts waiting for the sidecar by default.
pub const QUEUE_DEFAULT: usize = 4;
/// The allowed budgets, in milliseconds.
const BUDGET_MS: std::ops::RangeInclusive<u64> = 100..=30_000;
/// The allowed queue lengths.
const QUEUE: std::ops::RangeInclusive<usize> = 1..=64;
/// The longest join gap, in milliseconds.
const JOIN_GAP_MS_MAX: u64 = 10_000;

/// `[kantha]` as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct KanthaSection {
    command: Option<PathBuf>,
    arguments: Option<Vec<String>>,
    show_errors: Option<bool>,
    budget_ms: Option<u64>,
    queue_max: Option<usize>,
    join_gap_ms: Option<u64>,
}

/// How the sidecar is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarPlan {
    /// The program.
    pub program: PathBuf,
    /// Its arguments.
    pub arguments: Vec<String>,
    /// Whether its standard error goes to the hub's.
    pub show_errors: bool,
}

/// The checked settings of the speakers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KanthaPlan {
    /// The sidecar, when there is one.
    pub sidecar: Option<SidecarPlan>,
    /// Time the sidecar has for one part; past it the part has no turns from the sidecar.
    pub budget: Duration,
    /// Parts waiting for the sidecar at most; a part that finds it full has none.
    pub queue_max: usize,
    /// Two turns of one speaker this close (in milliseconds) become one.
    pub join_gap_ms: u64,
}

/// Checks `[kantha]`: `None` when there is no section; problems are added.
pub(crate) fn kantha_plan(
    section: Option<&KanthaSection>,
    problems: &mut Vec<String>,
) -> Option<KanthaPlan> {
    let section = section?;
    if !cfg!(feature = "kantha") {
        problems.push(
            "kantha: this shruti-server was built without the cargo feature `kantha`".to_owned(),
        );
        return None;
    }
    let sidecar = section.command.clone().map(|program| SidecarPlan {
        program,
        arguments: section.arguments.clone().unwrap_or_default(),
        show_errors: section.show_errors.unwrap_or(false),
    });
    if sidecar.is_none() && section.arguments.is_some() {
        problems.push("kantha.arguments: only with command".to_owned());
    }
    let budget_ms = section.budget_ms.unwrap_or(BUDGET_MS_DEFAULT);
    if !BUDGET_MS.contains(&budget_ms) {
        problems.push("kantha.budget_ms: 100 to 30000".to_owned());
    }
    let queue_max = section.queue_max.unwrap_or(QUEUE_DEFAULT);
    if !QUEUE.contains(&queue_max) {
        problems.push("kantha.queue_max: 1 to 64".to_owned());
    }
    let join_gap_ms = section.join_gap_ms.unwrap_or(0);
    if join_gap_ms > JOIN_GAP_MS_MAX {
        problems.push("kantha.join_gap_ms: 0 to 10000".to_owned());
    }
    Some(KanthaPlan {
        sidecar,
        budget: Duration::from_millis(budget_ms),
        queue_max,
        join_gap_ms,
    })
}

#[cfg(test)]
#[allow(clippy::cognitive_complexity, clippy::too_many_lines)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Option<KanthaPlan>, Vec<String>) {
        let section: KanthaSection = toml::from_str(text).unwrap();
        let mut problems = Vec::new();
        (kantha_plan(Some(&section), &mut problems), problems)
    }

    // covers: REQ-SPEAKERS-007
    #[test]
    fn the_section_turns_speakers_on_and_its_values_are_checked() {
        let mut problems = Vec::new();
        assert_eq!(
            kantha_plan(None, &mut problems),
            None,
            "off without the section"
        );
        let (plan, problems) = read("");
        if !cfg!(feature = "kantha") {
            assert!(plan.is_none() && problems[0].contains("feature `kantha`"));
            return;
        }
        let plan = plan.unwrap();
        assert!(problems.is_empty());
        assert_eq!(plan.sidecar, None);
        assert_eq!(plan.budget, Duration::from_millis(BUDGET_MS_DEFAULT));
        let (plan, _) = read("command = \"/bin/kantha-sidecar\"\narguments = [\"-q\"]");
        assert_eq!(plan.unwrap().sidecar.unwrap().arguments, ["-q"]);
        let (_, problems) = read("budget_ms = 50\nqueue_max = 0\njoin_gap_ms = 20000");
        assert_eq!(problems.len(), 3, "{problems:?}");
        let (_, problems) = read("arguments = [\"-q\"]");
        assert!(problems[0].contains("only with command"));
    }
}
