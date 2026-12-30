//! `[sankshep]`: the optional compressed sound path, off unless `enabled = true` (it is gated;
//! see `docs/sankshep.md`). When on, the hub takes Sankshep parts, says so in every welcome, and
//! decodes them in a supervised sidecar.
//!
//! ```toml
//! [sankshep]
//! enabled = false                            # off by default
//! decoder = "/usr/local/bin/shruti-sankshep-sidecar"   # needed when enabled
//! arguments = []                             # its arguments
//! pinned = "libopus 1.6.1"                   # the decoder it must name when ready
//! timeout_ms = 5000                          # one part's decode, 100 to 60000
//! restarts_max = 5                           # starts a minute, 1 to 100
//! store_bytes_max = 67108864                 # packets kept for hearing and forwarding
//! ```

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use shruti_sankshep_sidecar::{DecoderSettings, SidecarCommand};

/// Packets kept for hearing and forwarding by default: 64 MiB, hours of Sankshep sound.
pub const STORE_BYTES_DEFAULT: u64 = 64 << 20;
/// The allowed decode times, in milliseconds.
const TIMEOUT_MS: std::ops::RangeInclusive<u64> = 100..=60_000;
/// The allowed starts a minute.
const RESTARTS: std::ops::RangeInclusive<u32> = 1..=100;

/// `[sankshep]` as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SankshepSection {
    enabled: Option<bool>,
    decoder: Option<PathBuf>,
    arguments: Option<Vec<String>>,
    pinned: Option<String>,
    timeout_ms: Option<u64>,
    restarts_max: Option<u32>,
    store_bytes_max: Option<u64>,
    show_errors: Option<bool>,
}

/// The checked settings of an enabled Sankshep.
#[derive(Clone, Debug)]
pub struct SankshepPlan {
    /// How the decoder sidecar is started and supervised.
    pub decoder: DecoderSettings,
    /// The most bytes of packets kept at once; the oldest part goes first.
    pub store_bytes_max: u64,
}

/// Checks `[sankshep]`: `None` when it is off; problems are added.
pub(crate) fn sankshep_plan(
    section: &SankshepSection,
    problems: &mut Vec<String>,
) -> Option<SankshepPlan> {
    if section.enabled != Some(true) {
        return None;
    }
    let Some(program) = section.decoder.clone() else {
        problems.push("sankshep.decoder: needed when sankshep is enabled".to_owned());
        return None;
    };
    let mut command = SidecarCommand::new(program, &[]);
    command.arguments = section
        .arguments
        .iter()
        .flatten()
        .map(std::ffi::OsString::from)
        .collect();
    command.show_errors = section.show_errors.unwrap_or(false);
    let mut decoder = DecoderSettings::new(command);
    decoder.pinned = section.pinned.clone();
    if let Some(timeout) = within(section.timeout_ms, &TIMEOUT_MS, "timeout_ms", problems) {
        decoder.decode_budget = Duration::from_millis(timeout);
    }
    if let Some(restarts) = within(section.restarts_max, &RESTARTS, "restarts_max", problems) {
        decoder.starts_max = restarts;
    }
    let store_bytes_max = section.store_bytes_max.unwrap_or(STORE_BYTES_DEFAULT);
    if store_bytes_max == 0 {
        problems.push("sankshep.store_bytes_max: above 0".to_owned());
    }
    Some(SankshepPlan {
        decoder,
        store_bytes_max,
    })
}

/// A value within its range, or a problem named after its key.
fn within<T: PartialOrd + Copy + std::fmt::Display>(
    value: Option<T>,
    range: &std::ops::RangeInclusive<T>,
    key: &str,
    problems: &mut Vec<String>,
) -> Option<T> {
    let value = value?;
    if range.contains(&value) {
        return Some(value);
    }
    problems.push(format!(
        "sankshep.{key}: {} to {}",
        range.start(),
        range.end()
    ));
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Option<SankshepPlan>, Vec<String>) {
        let section: SankshepSection = toml::from_str(text).unwrap();
        let mut problems = Vec::new();
        (sankshep_plan(&section, &mut problems), problems)
    }

    // covers: REQ-SANKSHEP-001
    #[test]
    fn sankshep_is_off_unless_enabled_and_needs_its_decoder() {
        assert!(read("").0.is_none());
        assert!(read("enabled = false\ndecoder = \"/bin/x\"").0.is_none());
        let (none, problems) = read("enabled = true");
        assert!(none.is_none());
        assert_eq!(problems.len(), 1);
        let (plan, problems) =
            read("enabled = true\ndecoder = \"/bin/x\"\npinned = \"libopus 1.6.1\"");
        let plan = plan.unwrap();
        assert!(problems.is_empty());
        assert_eq!(plan.decoder.pinned.as_deref(), Some("libopus 1.6.1"));
        assert_eq!(plan.store_bytes_max, STORE_BYTES_DEFAULT);
    }

    // covers: REQ-SANKSHEP-001
    #[test]
    fn sankshep_values_out_of_range_are_named() {
        let (_plan, problems) =
            read("enabled = true\ndecoder = \"/bin/x\"\ntimeout_ms = 5\nrestarts_max = 0");
        assert_eq!(problems.len(), 2);
        assert!(problems[0].starts_with("sankshep.timeout_ms"));
        let unknown: Result<SankshepSection, _> = toml::from_str("codec = \"x\"");
        assert!(unknown.is_err());
    }
}
