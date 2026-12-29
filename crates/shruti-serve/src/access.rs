//! Who is calling, and what they may do. A transport names the caller from its own
//! credentials (a bearer token, the peer's address) through [`Identify`]; the hub asks
//! [`shruti_server::Authorise`] for every open, attach and message. [`Access`] does both from
//! a list of tokens, each with a principal and its roles, or lets every caller on this computer
//! in, for development. With neither, nobody gets in. The monitoring numbers on the main
//! listener (`GET /metrics`) are for principals with the role `metrics` only (and for callers on
//! this computer under `allow-local`); a `metrics_address` listener of its own needs no caller.

use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;

use shruti_server::{Ask, Authorise, Caller, Role};

/// The principal of every caller let in by [`Access::allow_local`].
pub const LOCAL_PRINCIPAL: &str = "local";

/// What a request carries to name its caller.
#[derive(Clone, Copy, Debug, Default)]
pub struct Credentials<'a> {
    /// The token of an `Authorization: Bearer` header (or of the WebSocket protocol
    /// `bearer.<token>`).
    pub bearer: Option<&'a str>,
    /// The peer's address.
    pub peer: Option<SocketAddr>,
}

/// Names the caller of a request.
///
/// # Contract
///
/// Answers quickly, never panics, and never logs a token. `None`: the caller is not known, and
/// the request is refused as not allowed.
pub trait Identify: Send + Sync {
    /// The caller, if the credentials name one.
    fn identify(&self, credentials: &Credentials<'_>) -> Option<Caller>;

    /// Whether the caller may read the monitoring numbers on the main listener. Nobody, unless
    /// the host says otherwise.
    fn may_read_metrics(&self, caller: &Caller) -> bool {
        let _nobody = caller;
        false
    }
}

/// A token, its principal and its roles.
struct Grant {
    principal: String,
    token: String,
    roles: BTreeSet<Role>,
    delegate: bool,
    metrics: bool,
}

/// Tokens and their rights, and whether callers on this computer may do everything.
#[derive(Default)]
pub struct Access {
    grants: Vec<Grant>,
    local: bool,
    /// The host's HTTP hooks (`mode = "http"`), which answer instead of the tokens.
    hooks: Option<std::sync::Arc<crate::hooks::HttpHooks>>,
}

/// Why a token was not added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GrantError {
    /// The token is empty.
    EmptyToken,
    /// The principal is empty or is the one kept for callers on this computer.
    BadPrincipal,
    /// Another grant has the same token.
    SameToken,
}

impl Access {
    /// Nobody may do anything.
    #[must_use]
    pub fn deny_all() -> Access {
        Access::default()
    }

    /// Adds a token for a principal with these roles.
    ///
    /// # Errors
    ///
    /// An empty token, a principal that is empty or [`LOCAL_PRINCIPAL`], or a token given twice.
    pub fn grant(
        &mut self,
        principal: &str,
        token: &str,
        roles: &[Role],
    ) -> Result<(), GrantError> {
        if token.is_empty() {
            return Err(GrantError::EmptyToken);
        }
        if principal.is_empty() || principal == LOCAL_PRINCIPAL {
            return Err(GrantError::BadPrincipal);
        }
        if self.grants.iter().any(|grant| same(&grant.token, token)) {
            return Err(GrantError::SameToken);
        }
        self.grants.push(Grant {
            principal: principal.to_owned(),
            token: token.to_owned(),
            roles: roles.iter().copied().collect(),
            delegate: false,
            metrics: false,
        });
        Ok(())
    }

    /// Lets a principal's tokens act for other people (`onBehalfOf` in a hello): a service that
    /// opens sessions for its users.
    pub fn allow_delegation(&mut self, principal: &str) {
        for grant in self
            .grants
            .iter_mut()
            .filter(|grant| grant.principal == principal)
        {
            grant.delegate = true;
        }
    }

    /// Lets a principal's tokens read the monitoring numbers on the main listener (the role
    /// `metrics` in the config file).
    pub fn allow_metrics(&mut self, principal: &str) {
        for grant in self
            .grants
            .iter_mut()
            .filter(|grant| grant.principal == principal)
        {
            grant.metrics = true;
        }
    }

    /// Asks the host's HTTP hooks who a caller is and what it may do (`mode = "http"`).
    #[must_use]
    pub fn with_hooks(mut self, hooks: std::sync::Arc<crate::hooks::HttpHooks>) -> Access {
        self.hooks = Some(hooks);
        self
    }

    /// The host's HTTP hooks, if any (for the admin API's grants).
    #[must_use]
    pub fn hooks(&self) -> Option<&std::sync::Arc<crate::hooks::HttpHooks>> {
        self.hooks.as_ref()
    }

    /// Whether callers from a loopback address are let in by their address alone.
    #[must_use]
    pub const fn is_local(&self) -> bool {
        self.local
    }

    /// Lets every caller from a loopback address in as [`LOCAL_PRINCIPAL`], with every role. For
    /// development on one computer only.
    #[must_use]
    pub const fn allow_local(mut self) -> Access {
        self.local = true;
        self
    }
}

impl Identify for Access {
    fn identify(&self, credentials: &Credentials<'_>) -> Option<Caller> {
        if let Some(hooks) = &self.hooks {
            return credentials
                .bearer
                .and_then(|token| hooks.identify(token, credentials.peer));
        }
        if let Some(bearer) = credentials.bearer {
            let found = self.grants.iter().find(|grant| same(&grant.token, bearer));
            return found.map(|grant| Caller::new(&grant.principal));
        }
        let loopback = credentials.peer.is_some_and(|peer| peer.ip().is_loopback());
        (self.local && loopback).then(|| Caller::new(LOCAL_PRINCIPAL))
    }

    fn may_read_metrics(&self, caller: &Caller) -> bool {
        if self.local && caller.principal == LOCAL_PRINCIPAL {
            return true;
        }
        self.grants
            .iter()
            .any(|grant| grant.principal == caller.principal && grant.metrics)
    }
}

impl Authorise for Access {
    fn reason(&self, caller: &Caller, ask: &Ask<'_>) -> Option<String> {
        let hooks = self.hooks.as_ref()?;
        let dictation = match ask {
            Ask::Send { dictation, .. } | Ask::Attach { dictation, .. } => dictation.as_str(),
            Ask::Open { .. } | Ask::Delegate { .. } => return None,
            // An ask added to shruti-server after this crate has no reason here.
            _ => return None,
        };
        let person = caller.on_behalf_of.as_deref().unwrap_or(&caller.principal);
        hooks.reason(dictation, person)
    }

    fn allows(&self, caller: &Caller, ask: &Ask<'_>) -> bool {
        if let Some(hooks) = &self.hooks {
            return hooks.authorise(caller, ask);
        }
        if self.local && caller.principal == LOCAL_PRINCIPAL {
            return true;
        }
        let role = match ask {
            Ask::Open { role, .. } | Ask::Attach { role, .. } | Ask::Send { role, .. } => *role,
            Ask::Delegate { .. } => {
                return self
                    .grants
                    .iter()
                    .any(|grant| grant.principal == caller.principal && grant.delegate);
            }
            // An ask added to shruti-server after this crate is refused.
            _ => return false,
        };
        self.grants
            .iter()
            .any(|grant| grant.principal == caller.principal && grant.roles.contains(&role))
    }
}

impl fmt::Debug for Access {
    /// Tokens and principals are not shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Access")
            .field("tokens", &self.grants.len())
            .field("local", &self.local)
            .finish()
    }
}

/// Compares two tokens in a time that does not depend on where they first differ.
fn same(known: &str, given: &str) -> bool {
    let (known, given) = (known.as_bytes(), given.as_bytes());
    let differences = known
        .iter()
        .zip(given.iter())
        .fold(0_u8, |seen, (left, right)| seen | (left ^ right));
    differences == 0 && known.len() == given.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shruti_server::DictationId;

    fn open(role: Role) -> Ask<'static> {
        Ask::Open {
            profile: "notes",
            role,
        }
    }

    // covers: REQ-SERVE-005
    #[test]
    fn nobody_gets_in_by_default() {
        let access = Access::deny_all();
        let peer = Some("127.0.0.1:9".parse().unwrap());
        let credentials = Credentials { bearer: None, peer };
        assert_eq!(access.identify(&credentials), None);
        assert!(!access.allows(&Caller::new(LOCAL_PRINCIPAL), &open(Role::Viewer)));
    }

    // covers: REQ-SERVE-005
    #[test]
    fn a_token_gives_its_roles_only() {
        let mut access = Access::deny_all();
        access.grant("desk", "secret-1", &[Role::Editor]).unwrap();
        let credentials = Credentials {
            bearer: Some("secret-1"),
            peer: None,
        };
        let caller = access.identify(&credentials).unwrap();
        assert!(access.allows(&caller, &open(Role::Editor)));
        assert!(!access.allows(&caller, &open(Role::Speaker)));
        let wrong = Credentials {
            bearer: Some("secret-2"),
            peer: None,
        };
        assert_eq!(access.identify(&wrong), None);
        assert_eq!(
            access.grant("local", "x", &[]),
            Err(GrantError::BadPrincipal)
        );
        assert_eq!(
            access.grant("b", "secret-1", &[]),
            Err(GrantError::SameToken)
        );
        assert!(!format!("{access:?}").contains("secret"));
    }

    // covers: REQ-SERVE-017
    #[test]
    fn only_a_delegating_token_may_act_for_people() {
        let mut access = Access::deny_all();
        access
            .grant("service", "secret-s", &[Role::Speaker])
            .unwrap();
        access.grant("desk", "secret-d", &[Role::Speaker]).unwrap();
        access.allow_delegation("service");
        let person = Ask::Delegate {
            on_behalf_of: "a person",
        };
        assert!(access.allows(&Caller::new("service"), &person));
        assert!(!access.allows(&Caller::new("desk"), &person));
    }

    // covers: REQ-SERVE-030
    #[test]
    fn only_the_metrics_role_reads_the_numbers() {
        let mut access = Access::deny_all();
        access
            .grant(
                "desk",
                "secret-d",
                &[Role::Speaker, Role::Editor, Role::Viewer],
            )
            .unwrap();
        access.grant("monitor", "secret-m", &[]).unwrap();
        access.allow_metrics("monitor");
        assert!(!access.may_read_metrics(&Caller::new("desk")));
        assert!(access.may_read_metrics(&Caller::new("monitor")));
        let local = Access::deny_all().allow_local();
        assert!(local.may_read_metrics(&Caller::new(LOCAL_PRINCIPAL)));
        assert!(local.is_local() && !access.is_local());
    }

    // covers: REQ-SERVE-005
    #[test]
    fn allow_local_lets_in_only_loopback() {
        let access = Access::deny_all().allow_local();
        let local = Credentials {
            bearer: None,
            peer: Some("127.0.0.1:9".parse().unwrap()),
        };
        let remote = Credentials {
            bearer: None,
            peer: Some("192.0.2.7:9".parse().unwrap()),
        };
        let caller = access.identify(&local).unwrap();
        let dictation = DictationId::parse("d-1").unwrap();
        let send = Ask::Send {
            dictation: &dictation,
            role: Role::Speaker,
        };
        assert!(access.allows(&caller, &send));
        assert_eq!(access.identify(&remote), None);
    }
}
