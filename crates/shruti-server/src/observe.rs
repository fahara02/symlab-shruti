//! What a host may watch, for monitoring: every call's steps after they were journalled, the
//! sessions attached and detached by role, the sessions closed as too slow, and handovers. The
//! hub calls the host's [`Observe`] under the dictation's lock, so it must be quick; it gets the
//! steps themselves, text included, and must keep no text or sound of its own (count, never
//! copy).

use shruti_core::{Settings, Step};

use crate::id::DictationId;
use crate::role::Role;

/// One call of a dictation, as the hub saw it.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Observed<'a> {
    /// The dictation.
    pub dictation: &'a DictationId,
    /// Its settings, to name its recognisers.
    pub settings: &'a Settings,
    /// The steps of the call.
    pub steps: &'a [Step],
    /// Whether the steps' events were written to the journal; `false` when it failed and the
    /// dictation ended. True also when there was nothing to write.
    pub journalled: bool,
}

impl<'a> Observed<'a> {
    /// A call as the hub saw it, for a host that tests its own watcher.
    #[must_use]
    pub const fn new(
        dictation: &'a DictationId,
        settings: &'a Settings,
        steps: &'a [Step],
        journalled: bool,
    ) -> Observed<'a> {
        Observed {
            dictation,
            settings,
            steps,
            journalled,
        }
    }
}

/// The host's watcher.
///
/// # Contract
///
/// Returns quickly, never panics, never calls back into the hub, and keeps no text or sound.
pub trait Observe: Send + Sync {
    /// After the steps of one call were journalled and before clients see them.
    fn steps(&self, observed: &Observed<'_>);

    /// A session was attached with a role.
    fn attached(&self, role: Role);

    /// A session with a role was detached or closed.
    fn detached(&self, role: Role);

    /// A session was closed because its queue was full.
    fn too_slow(&self, role: Role);

    /// A speaker that hands over was taken over: it left after sending the rest of its sound,
    /// or (`timed_out`) the wait ended first and what it may still have is held for it. Nothing
    /// by default.
    fn handed_over(&self, timed_out: bool) {
        let _unwatched = timed_out;
    }
}

/// Watches nothing: the watcher a hub has until the host gives it one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unobserved;

impl Observe for Unobserved {
    fn steps(&self, _observed: &Observed<'_>) {}
    fn attached(&self, _role: Role) {}
    fn detached(&self, _role: Role) {}
    fn too_slow(&self, _role: Role) {}
}
