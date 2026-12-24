//! Internal faults. A broken rule inside the core's own code is a bug, not bad input: the step
//! that found it commits nothing and the dictation answers with `InternalFault`. The checks stay
//! on in release builds; the program is never stopped (guarantee 1).

/// A rule of the core's own that did not hold. `rule` names it, for the bug report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InternalFault {
    /// The name of the rule that did not hold, such as `"word-counted-once"`.
    pub rule: &'static str,
}

/// Returns an `InternalFault` naming `rule` unless `holds`.
///
/// ```
/// use shruti_core::{ensure, InternalFault};
/// assert_eq!(ensure(1 + 1 == 2, "arithmetic"), Ok(()));
/// assert_eq!(ensure(false, "never"), Err(InternalFault { rule: "never" }));
/// ```
pub fn ensure(holds: bool, rule: &'static str) -> Result<(), InternalFault> {
    if holds {
        return Ok(());
    }
    Err(InternalFault { rule })
}
