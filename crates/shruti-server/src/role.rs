//! Who may do what. Every client is attached with a role; the role decides which messages it may
//! send, and the host's [`Authorise`] hook decides whether a caller may have the role at all. The
//! hook is asked when a dictation is opened, when a client attaches and again for every message,
//! so a right withdrawn by the host ends the session at its next message. With no hook the hub
//! uses [`DenyAll`]: nobody gets in by default.

use std::fmt;

use crate::id::DictationId;
use crate::message::ClientCommand;

/// What a client may do in a dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Role {
    /// Sends the sound, and may send every other command too: the person speaking usually
    /// edits on the same device. One speaker at a time per dictation.
    Speaker,
    /// Sends the person's commands (language, focus, undo, answer, edited), never sound, cuts,
    /// pauses or stop.
    Editor,
    /// Only reads.
    Viewer,
}

impl Role {
    /// Whether a client with this role may send the command.
    ///
    /// ```
    /// use shruti_server::{ClientCommand, Role};
    /// assert!(Role::Speaker.may_send(&ClientCommand::Pause));
    /// assert!(!Role::Editor.may_send(&ClientCommand::Pause));
    /// assert!(Role::Editor.may_send(&ClientCommand::Undo { part: None }));
    /// assert!(!Role::Viewer.may_send(&ClientCommand::Undo { part: None }));
    /// ```
    #[must_use]
    pub const fn may_send(self, command: &ClientCommand) -> bool {
        match self {
            Role::Speaker => true,
            Role::Editor => command.is_persons(),
            Role::Viewer => false,
        }
    }

    /// The role's name as the protocol writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Role::Speaker => "speaker",
            Role::Editor => "editor",
            Role::Viewer => "viewer",
        }
    }
}

/// Who is asking, as the host's authentication named them. The transport fills it in from its
/// own credentials (a token's subject, a certificate's name); the hub only passes it to the hook
/// and compares it on revoke.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Caller {
    /// The host's name for the caller: a person, or a service acting for people.
    pub principal: String,
    /// The person a service acts for, when it says so in its hello; the hook must allow the
    /// service to delegate ([`Ask::Delegate`]).
    pub on_behalf_of: Option<String>,
}

impl Caller {
    /// A caller with this name, acting for itself.
    #[must_use]
    pub fn new(principal: &str) -> Caller {
        Caller {
            principal: principal.to_owned(),
            on_behalf_of: None,
        }
    }

    /// The same caller acting for a person (or for itself, with `None`).
    #[must_use]
    pub fn acting_for(self, person: Option<&str>) -> Caller {
        Caller {
            on_behalf_of: person.map(str::to_owned),
            ..self
        }
    }

    /// The name the hub's per-caller limits count against: the person a service acts for (with
    /// the service's name, so two services' people never share a count), or the caller itself.
    /// A service acting for many people thus does not share one person's limits among them all.
    #[must_use]
    pub fn accountable(&self) -> String {
        match &self.on_behalf_of {
            Some(person) => format!("{}\u{0}{person}", self.principal),
            None => self.principal.clone(),
        }
    }

    /// Whether either name is this one: the service's or the person's. A host's transport may
    /// put a prefix on the principal ending in U+001F (a tenant, say): the name after it counts.
    #[must_use]
    pub fn named(&self, name: &str) -> bool {
        let own = self
            .principal
            .rsplit_once('\u{1f}')
            .map_or(self.principal.as_str(), |(_prefix, own)| own);
        self.principal == name || own == name || self.on_behalf_of.as_deref() == Some(name)
    }
}

impl fmt::Debug for Caller {
    /// The name may name a person: only its length is shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Caller")
            .field("principal_chars", &self.principal.chars().count())
            .field(
                "on_behalf_of_chars",
                &self
                    .on_behalf_of
                    .as_ref()
                    .map(|person| person.chars().count()),
            )
            .finish()
    }
}

/// What a caller asks to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Ask<'a> {
    /// Open a new dictation of this profile, and attach to it with this role.
    Open {
        /// The profile's name.
        profile: &'a str,
        /// The role it will have.
        role: Role,
    },
    /// Attach to a dictation with a role.
    Attach {
        /// The dictation.
        dictation: &'a DictationId,
        /// The role.
        role: Role,
    },
    /// Act for another person (the caller's `on_behalf_of`): asked before the open or attach.
    Delegate {
        /// The person.
        on_behalf_of: &'a str,
    },
    /// Send one message in a session it already has.
    Send {
        /// The dictation.
        dictation: &'a DictationId,
        /// The session's role.
        role: Role,
    },
}

/// The host's decision about who may do what.
///
/// # Contract
///
/// Answers quickly (it is asked for every message, sound frames included) and never panics.
/// `false` for [`Ask::Send`] ends that session with [`crate::CloseReason::Revoked`].
pub trait Authorise: Send + Sync {
    /// Whether the caller may do what it asks.
    fn allows(&self, caller: &Caller, ask: &Ask<'_>) -> bool;

    /// The host's own reason for refusing an ask it just refused (shown to the client in the
    /// closing message, such as "consentWithdrawn"); `None` by default.
    fn reason(&self, caller: &Caller, ask: &Ask<'_>) -> Option<String> {
        let _unused = (caller, ask);
        None
    }
}

/// Allows nothing: the hook a hub has until the host gives it one.
#[derive(Clone, Copy, Debug, Default)]
pub struct DenyAll;

impl Authorise for DenyAll {
    fn allows(&self, _caller: &Caller, _ask: &Ask<'_>) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers: REQ-SERVER-014
    #[test]
    fn a_callers_name_is_not_shown() {
        let shown = format!("{:?}", Caller::new("someone@example.org"));
        assert!(!shown.contains("someone"), "{shown}");
    }
}
