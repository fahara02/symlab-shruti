//! What the server notes on a dictation in the hub (`Hub::note`), so a restart keeps it: the
//! label the host opened it with, the trace its sessions came with, and the grants the host gave
//! or took back since. The hub keeps notes beside the dictation's journal; at a start the server
//! reads them back into its grants and traces.

use serde_json::{Value, json};
use shruti_server::{DictationId, Hub, Role};

use crate::hooks::{HostGrant, HttpHooks};
use crate::nadi::trace::TraceParent;

/// The host's label, given at open.
pub const LABEL: &str = "label";
/// The trace a session of the dictation came with (`traceparent`), as it came.
pub const TRACEPARENT: &str = "traceparent";
/// Before a person's name: the grant the host gave that person (roles and until when); a grant
/// taken back is kept with no roles.
pub const GRANT: &str = "grant:";

/// A grant as a note: `{ "roles": [...], "untilMs": n | null }`.
#[must_use]
pub fn grant_note(grant: &HostGrant) -> String {
    let roles: Vec<&str> = grant.roles.iter().map(|role| role.name()).collect();
    json!({ "roles": roles, "untilMs": grant.until_ms }).to_string()
}

/// A grant from its note; `None` when it does not read.
#[must_use]
pub fn grant_of(note: &str) -> Option<HostGrant> {
    let value: Value = serde_json::from_str(note).ok()?;
    let roles = value
        .get("roles")?
        .as_array()?
        .iter()
        .map(|role| match role.as_str()? {
            "speaker" => Some(Role::Speaker),
            "editor" => Some(Role::Editor),
            "viewer" => Some(Role::Viewer),
            _ => None,
        })
        .collect::<Option<Vec<Role>>>()?;
    let until_ms = match value.get("untilMs") {
        None | Some(Value::Null) => None,
        Some(until) => Some(until.as_u64()?),
    };
    Some(HostGrant { roles, until_ms })
}

/// Gives the hooks back the grants noted on every dictation in the hub (after a restart).
pub fn restore_grants(hub: &Hub, hooks: &HttpHooks) {
    for id in hub.dictation_ids() {
        let Some(status) = hub.status(&id) else {
            continue;
        };
        for (key, note) in &status.notes {
            let Some(person) = key.strip_prefix(GRANT) else {
                continue;
            };
            if let Some(grant) = grant_of(note) {
                hooks.grant(id.as_str(), person, grant);
            }
        }
    }
}

/// The trace noted on a dictation, if any.
#[must_use]
pub fn trace_of(hub: &Hub, dictation: &DictationId) -> Option<TraceParent> {
    let status = hub.status(dictation)?;
    status
        .notes
        .get(TRACEPARENT)
        .and_then(|text| TraceParent::parse(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVE-063
    #[test]
    fn a_grant_reads_back_from_its_note() {
        let grant = HostGrant {
            roles: vec![Role::Speaker, Role::Viewer],
            until_ms: Some(1_798_400_000_000),
        };
        assert_eq!(grant_of(&grant_note(&grant)), Some(grant));
        let taken_back = HostGrant {
            roles: Vec::new(),
            until_ms: None,
        };
        assert_eq!(grant_of(&grant_note(&taken_back)), Some(taken_back));
        assert_eq!(grant_of("{\"roles\":[\"owner\"]}"), None);
        assert_eq!(grant_of("not json"), None);
    }

    fn hooks() -> HttpHooks {
        // Nothing listens there: a grant answers before any call.
        HttpHooks::new(crate::hooks::HookSettings {
            identify_url: "http://127.0.0.1:9/identify".to_owned(),
            authorise_url: "http://127.0.0.1:9/authorise".to_owned(),
            vocabulary_url: None,
            token: None,
            cache: std::time::Duration::ZERO,
            timeout: std::time::Duration::from_millis(200),
        })
    }

    // covers: REQ-SERVE-063
    #[test]
    fn grants_noted_on_a_dictation_come_back_to_the_hooks() {
        use shruti_server::contract::fixture::{Fixture, PROFILE, hub_settings};
        use shruti_server::{Ask, Caller};
        let fixture = Fixture::new(hub_settings()).unwrap();
        let id = fixture.hub.open_unattended(PROFILE, "host").unwrap();
        let given = HostGrant {
            roles: vec![Role::Speaker],
            until_ms: None,
        };
        let taken = HostGrant {
            roles: Vec::new(),
            until_ms: None,
        };
        assert!(
            fixture
                .hub
                .note(&id, "grant:person-a", Some(&grant_note(&given)))
        );
        assert!(
            fixture
                .hub
                .note(&id, "grant:person-b", Some(&grant_note(&taken)))
        );
        let hooks = hooks();
        restore_grants(&fixture.hub, &hooks);
        let for_person = |person: &str| Caller::new("service").acting_for(Some(person));
        let speak = Ask::Attach {
            dictation: &id,
            role: Role::Speaker,
        };
        let view = Ask::Attach {
            dictation: &id,
            role: Role::Viewer,
        };
        assert!(hooks.authorise(&for_person("person-a"), &speak));
        assert!(!hooks.authorise(&for_person("person-a"), &view));
        assert!(
            !hooks.authorise(&for_person("person-b"), &speak),
            "taken back"
        );
    }
}
