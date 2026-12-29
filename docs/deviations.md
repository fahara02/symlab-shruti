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
| DEV-002 | `clippy::float_arithmetic` is denied | `crates/shruti-native/src/worker/pcm.rs` (`to_float`) | The native runtimes take float samples; turning 16-bit samples into floats needs one division by 32768, which is exact. All decisions stay in whole numbers. | None beyond float rounding of the samples handed to a model. |
| DEV-003 | `deprecated` items are not used | `crates/shruti-hear/src/http/mod.rs` (`ring_provider`), `crates/shruti-setu/src/socket.rs` (`ring_provider`), `crates/shruti-place-ai/src/http/mod.rs`, `crates/shruti-serve/src/listen.rs`, `crates/shruti-serve/src/hooks.rs` | rustls marks its `ring` crypto backend as deprecated because ring has no post-quantum key exchange. The alternative, aws-lc-rs, is a large C build with OpenSSL licence terms. | No post-quantum key exchange; TLS 1.2 and 1.3 are otherwise unchanged. To be revisited when ring or a light alternative offers it. |
| DEV-004 | No `unsafe` code | `crates/shruti-native/src/worker/engines/litert.rs`, only with feature `tflite` | Calling the LiteRT C library needs a foreign-function edge. Every block carries a `// SAFETY:` reason; struct sizes are asserted at compile time. | A wrong declaration or a changed LiteRT ABI could corrupt memory, but only inside the worker process: the host gets `Crashed` and restarts it. |
| DEV-005 | The code standard's lints | `crates/shruti-serve/src/proto/mod.rs` (the gRPC code generated from `shruti.proto`) | The code is generated at build time from the protocol file, so it cannot drift from it; hand-editing it to meet the standard would undo that. | None in our own code; the generated code is the widely used prost/tonic output. |
| DEV-006 | No `unsafe` code | `crates/shruti-ffi/src/lib.rs` | A C ABI (for Dart, Swift, Kotlin, C and WebAssembly hosts) reads and writes through the pointers it is given. Every pointer is checked for null; every block carries a `// SAFETY:` reason; the contract is on each function. | A host that breaks the stated contract (a freed handle, a short array) can corrupt memory in its own process. |
| DEV-007 | `clippy::as_conversions` is denied | `crates/shruti-ffi/src/lib.rs` (`whole`, the clip length) | Times, sequence numbers and lengths cross the C ABI as `double`, so a WebAssembly host passes plain numbers instead of BigInt; converting needs `as`. Values are clamped first and exact below 2^53. | None below 2^53 (285,000 years of milliseconds). |
| DEV-008 | `clippy::float_arithmetic` is denied | `crates/shruti-tula/src/lib.rs` (`Ratio::as_f64`) | Callers want a rate as a number to print or plot; one division turns the whole-number ratio into a float. Every count, comparison and rounding stays in whole numbers (`Ratio::permille`, `Ratio::compare`). | None beyond float rounding of a value only shown. |
