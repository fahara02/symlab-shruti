# Deviations from the code standard

A deviation is a numbered, reviewed exception to one rule of the code standard. Each one says
which rule it breaks, where, why, and what could go wrong because of it. A deviation is added
only when a review approves it, and removed as soon as the code no longer needs it.

`cargo xtask check` reads this list:

- Every `#[allow(...)]` or `#![allow(...)]` (and `expect`) in library code (`crates/*/src`, before
  `#[cfg(test)]`) must carry its deviation tag, such as `DEV-001`, in a comment on the same line
  or the line before it.
- A function that the recursion check reports may stay only with a tag on its `fn` line or the
  line before it.
- Every tag used in the code must be listed here, and every deviation listed here must still be
  used somewhere in the code; a stale entry fails the check.

Each deviation is one row of the table below, with its id in the first column.

| Id | Rule | Where | Reason | Risk |
|----|------|-------|--------|------|
| DEV-001 | `unsafe_code` is denied | `crates/shruti-core/tests/guarantees/bounded.rs`, `crates/shruti-core/tests/measure.rs` | A test that counts the core's allocations needs its own global allocator, and `GlobalAlloc` is an unsafe trait. The allocator only counts sizes and forwards every call to `System`. | None for the library: the code is in tests and never part of the crate. A mistake there could only make a test count wrongly. |
