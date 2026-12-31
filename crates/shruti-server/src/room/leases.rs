//! The speaker's lease: given in its welcome, it resumes that speaker; a new speaker gets a fresh
//! one, numbered after those given, so the one before resumes nothing.

use super::{Joining, Room};

impl Room {
    /// The speaker's lease after `joining` became the speaker: the one it resumed, or a fresh one.
    pub(super) fn lease_for(&mut self, joining: &Joining<'_>) -> String {
        if let Some(resumed) = joining
            .lease
            .filter(|lease| self.lease.as_deref() == Some(*lease))
        {
            return resumed.to_owned();
        }
        self.fresh_lease()
    }

    /// A new speaker's lease; the one before resumes nothing.
    pub(super) fn fresh_lease(&mut self) -> String {
        self.leases = self.leases.saturating_add(1);
        let lease = format!("{}.{}", self.id.as_str(), self.leases);
        self.lease = Some(lease.clone());
        lease
    }
}
