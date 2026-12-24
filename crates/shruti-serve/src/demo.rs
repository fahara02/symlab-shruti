//! `shruti-server --demo`: a whole server with nothing to set up. It listens on this computer
//! only, lets every caller there in, hears scripted words (no model), places them by rules into
//! a small inspection form, keeps its journal in memory and serves the console page.

/// The address the demo listens on unless `--listen` says otherwise.
pub const DEMO_ADDRESS: &str = "127.0.0.1:7700";

/// The demo's config, listening at `address`.
#[must_use]
pub fn config(address: &str) -> String {
    format!(
        r#"
[server]
listen = [{{ address = "{address}" }}]
console = true
shutdown_seconds = 2

[authorise]
mode = "allow-local"

[recognisers.stand-in]
kind = "scripted"
texts = [
  "inspection of pump four",
  "valve two is closed",
  "pressure reads twelve bar",
  "the left gauge is cracked",
]

[profiles.inspection.settings]
language = "en"
languages = [{{ code = "en", scripts = ["latin"] }}]
recognisers = [{{ name = "stand-in" }}]
keepsSound = false
liveWords = false
placement = true

[profiles.inspection.settings.layout]
fields = [{{ id = "equipment" }}, {{ id = "valves" }}, {{ id = "readings" }}, {{ id = "notes" }}]

[[profiles.inspection.fields]]
id = "equipment"
terms = ["pump", "inspection"]

[[profiles.inspection.fields]]
id = "valves"
terms = ["valve"]

[[profiles.inspection.fields]]
id = "readings"
terms = ["pressure", "bar", "reads"]

[[profiles.inspection.fields]]
id = "notes"
terms = ["gauge", "cracked"]
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-014
    #[test]
    fn the_demo_config_is_good_without_any_environment() {
        let plan = crate::config::check(&config(DEMO_ADDRESS), &|_name: &str| None);
        let plan = plan.unwrap();
        assert!(plan.console);
        assert!(plan.hub.profiles.contains_key("inspection"));
        assert!(!crate::profiles::text_leaves(&plan.profiles));
    }
}
