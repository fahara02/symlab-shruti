//! A session's slot among its principal's `sessions_per_principal_max`.

use std::sync::Arc;

use super::{Shared, lock};
use crate::message::Refusal;

/// One session counted against its principal's `sessions_per_principal_max`; dropping it gives
/// the slot back.
pub(crate) struct SessionSlot {
    /// The hub.
    pub(crate) shared: Arc<Shared>,
    principal: String,
}

impl SessionSlot {
    /// Takes a slot for the principal, or refuses when it has all its sessions already.
    pub(super) fn take(shared: &Arc<Shared>, principal: &str) -> Result<SessionSlot, Refusal> {
        let mut counts = lock(&shared.sessions_by_principal);
        let count = counts.entry(principal.to_owned()).or_insert(0);
        if *count >= shared.settings.sessions_per_principal_max {
            return Err(Refusal::OverLimit {
                limit: "sessions_per_principal_max",
            });
        }
        *count = count.saturating_add(1);
        Ok(SessionSlot {
            shared: Arc::clone(shared),
            principal: principal.to_owned(),
        })
    }
}

impl Drop for SessionSlot {
    fn drop(&mut self) {
        let mut counts = lock(&self.shared.sessions_by_principal);
        let left = counts
            .get(&self.principal)
            .map_or(0, |count| count.saturating_sub(1));
        if left == 0 {
            let _gone = counts.remove(&self.principal);
        } else {
            let _old = counts.insert(self.principal.clone(), left);
        }
    }
}
