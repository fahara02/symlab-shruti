# Contributing

Thanks for improving Symlab Shruti. Use Rust 1.85 or newer (edition 2024), with `clippy` and `rustfmt`:

```sh
cargo xtask check
```

`cargo xtask check` runs everything, in this order, and stops at the first group that fails:

| Group | What it checks |
|---|---|
| format | `cargo fmt --all -- --check`, as `rustfmt.toml` says (100 columns) |
| clippy | `cargo clippy --workspace --all-targets -- -D warnings`: every warning is an error |
| tests | `cargo test --workspace`: unit tests, the guarantee files and the simulator |
| own source checks | file size, line width, module names, layers, recursion, deviations, requirement trace |

CI runs the same command on Linux and Windows, and `cargo xtask same` on both. A rule counts only when a check
enforces it; if you add a rule, add its check to `xtask/`.

Two more tasks:

- `cargo xtask trace` prints which tests cover which requirement of `docs/requirements.md`.
- `cargo xtask same` runs the same-in-same-out guarantee and prints its digests.

The simulator runs 2000 seeded dictations by default. `SHRUTI_SEEDS=100000` runs more; `SHRUTI_SEED=1234` runs one
seed alone, and `SHRUTI_TRACE=1` prints its commands.

The wire formats are pinned by golden files: the journal's bytes (`crates/shruti-core/tests/wire_journal.rs`), the JSON
shapes (`crates/shruti-json/tests/wire_json.rs`) and the worker protocol (`crates/shruti-native/tests/wire_golden.rs`).
A change that moves one fails them; when it is on purpose, run the test with `SHRUTI_BLESS=1` to write the new files
and say so in `CHANGELOG.md`. The journals written by 0.1.0 are never blessed: they must keep reading.

Every decoder and parser of outside bytes has a fuzz target in `fuzz/` (nightly and cargo-fuzz; see
[fuzz/README.md](fuzz/README.md)). `cargo deny check` and `cargo semver-checks` run in CI
(`.github/workflows/supply-chain.yml`), as does a build with the oldest Rust each crate promises: 1.85, and 1.88
for `shruti-native` and the crates that use it.

## Contents

1. [The code standard](#the-code-standard)
2. [Layers](#layers)
3. [Compile time and run time](#compile-time-and-run-time)
4. [Dependency injection](#dependency-injection)
5. [No hardcoding](#no-hardcoding)
6. [Determinism](#determinism)
7. [Tests as evidence](#tests-as-evidence)
8. [Internal faults](#internal-faults)
9. [Deviations](#deviations)
10. [Guidelines we follow where they apply](#guidelines-we-follow-where-they-apply)
11. [Commits](#commits)

## The code standard

The limits are about how easily a newcomer can read the code:

| Rule | Limit | Checked by |
|---|---|---|
| Function | 40 lines | clippy `too_many_lines` |
| File | 450 lines of code before its unit tests; blank and comment lines not counted. One idea, named after it | xtask, file size |
| Complexity | 8 | clippy `cognitive_complexity` |
| Nesting | 3 | clippy `excessive_nesting`, set to 5 (see below) |
| Parameters | 4; more become a named struct | clippy `too_many_arguments` |
| Line width | 100 columns, in every Rust file | rustfmt and xtask, line width |
| Names | full words; no module called `utils`, `helpers`, `common` or `manager` | xtask, names |
| Public items | documented, with an example where it helps | `missing_docs`, an error under `-D warnings` |

**Nesting.** Clippy counts the `impl` block and the function body as levels of their own. The threshold in
`clippy.toml` is therefore 5: that is 3 inside a method, and stricter for a free function.

**No panics.** In library code `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, unchecked
indexing, unchecked arithmetic, `as` conversions and floating-point arithmetic are denied. Tests may use them.
Lints do not catch everything that can panic (`copy_from_slice` with unequal lengths, `split_at`, allocation), so the
random-input attacks stay.

**No `unsafe`.** Every crate forbids it, with one exception: `shruti-native` with the `tflite` feature, in
`worker/engines/litert.rs` only, where it calls the LiteRT C library (deviation DEV-004). Each block there states its
safety reason, and the struct layouts are checked at compile time.

**Every result is used.** `unused_must_use` is an error, and `let _ =` on a `Result` is refused. Bind a value you
really do not need to a named `_reason` so the reader sees it was meant.

**Order in a file.** A header comment saying what the file is for; imports; the types the main export needs; the main
exports; private functions in the order they are first used.

**Public API.** `crates/shruti-core/src/lib.rs` is the table of contents of the public API. Changing what it exports
needs a version step and a line in `CHANGELOG.md`.

**Sizes and names.** Sizes are explicit (`u32`, `u64`, `i16`); `usize` is for indexing only, never in events, the
encoding or public types. Names carry their unit and qualifier, most important word first: `part_ms_max`,
`kept_sound_ms_max`. Index, count and size are different things and are named so.

**Few dependencies.** `shruti-core` uses nothing outside `std`. Elsewhere each dependency needs a reason, a licence that
fits MIT and a fixed version.

## Layers

Crates are the big layers, modules the small ones. Cargo keeps the crates apart. Inside `shruti-core` the top-level
folders of `src/` are layers, lowest first:

```text
dictation/     runs a dictation: one command in, one step out
placement/     spans, word accounting, ownership of text, questions
recognition/   recogniser order, budgets, second hearing, settling live words
sound/         parts, offsets, the bounded sound store
model/         commands, events, wishes, layout, settings (raw and checked), defaults
encoding/      the canonical encoding of events
base/          units, ids, clips, heard text, internal faults: needs nothing
```

A file may use `crate::<layer>` only for its own layer or a lower one: imports go downwards only, never sideways and
never up. `cargo xtask check` enforces it, and reports any file outside a layer folder (`lib.rs` excepted). When two
layers seem to need each other, what they share moves down into a lower layer.

## Compile time and run time

| Fixed when it compiles | Decided when it runs |
|---|---|
| The kinds of commands, events, failures, refusals and field shapes | Which layout, languages, word lists, recognisers and limits |
| Units are types of their own: `Samples`, `SampleOffset`, `PartNo`, `TimeMs`, `DurationMs`, `Revision`, `Permille` … They cannot be mixed up | Their values |
| A dictation starts only from **checked** settings. The host writes `SettingsDraft`, `LayoutDraft`, `LimitsDraft`; `Settings::check` turns them into `Settings`, a different type | The check itself, which reports every problem at once |
| What must not exist: placed text without a source span, an event without a number, heard text that prints | Whether this span, this answer, this order is valid |
| Every `match` over our own enums is complete, with no catch-all arm (`wildcard_enum_match_arm` is denied) | Unknown input from outside: a typed refusal |

- Checked definitions do not change. Settings and layout are frozen for one dictation; new ones count from the next.
- Compile-fail tests in `shruti-core`'s crate documentation prove part of the left column: placed text without a
  source span, unchecked settings and heard text that prints do not compile.
- Do not press run-time facts into types. If a type trick makes the public API harder to read, a run-time check with a
  clear error is better.

## Dependency injection

`shruti-core` needs no traits and holds no implementations. It returns wishes (`Wish::Hear`, `Wish::ReadLive`,
`Wish::Place`, `Wish::Forget`) and the host answers them with `Command::Result`. That is its injection.

For the crates around the core:

- Whatever touches the world is a small trait, defined by the layer that needs it: clock, recogniser, speech detector,
  placer, journal, sender, measurements. One purpose each, with its contract in its doc comment.
- Implementations are passed in through the constructor. No global state, no singletons, no service locator, no
  framework.
- Only the programs (`shruti-server`, `shruti-bench`, the native worker) choose real implementations. Only they read environment
  variables or files.
- Each trait gets a contract test suite that any implementation can run, so a third party can prove its own recogniser.
- No abstraction in advance: a trait needs two real users, and a test double counts as one.

## No hardcoding

- A new language, layout, recogniser order or word list needs settings, not code. A new recogniser needs one trait and
  no change in the core.
- No language, trade, provider, address, limit or time inside the logic.
- Every default lives in `crates/shruti-core/src/model/defaults.rs` as a named `Bound`: its name (with its unit), the
  default, the allowed range, and a comment that gives the reason. `Settings::check` holds every value to its range and
  checks limits against each other (for example `part_ms_max <= kept_sound_ms_max`).
- Real constants are named too, next to the reason they hold.

## Determinism

The same commands, moments and answers give the same events, byte for byte, on every system (guarantee 13).

- The core has no clock, randomness, thread, environment, input or output. Every command carries its moment; a moment
  earlier than the last counts as the last.
- No iteration over unordered maps: use `BTreeMap` and `BTreeSet`.
- Decisions use whole numbers. Confidence and shares are in thousandths (`Permille`); time in milliseconds; sound in
  samples.
- Ties have a written rule, in the comment where they are decided. Ids come from counters.
- Events have one canonical encoding that starts with its version (`ENCODING_VERSION`). A tag never changes meaning.

## Tests as evidence

- **Guarantees.** Each of the 13 guarantees of `DESIGN.md` has its own attack file in
  `crates/shruti-core/tests/guarantees/`. A guarantee is written in the README only when its file exists and passes.
- **Simulator.** `crates/shruti-core/tests/simulation.rs` runs whole seeded dictations with every fault of the world
  (lost, doubled, swapped and late frames, missing parts, failing and hanging recognisers and placers, the person's
  edits, crashes and rebuilds) and checks every guarantee at every step. A failure prints its seed.
- **Trace.** Every requirement in `docs/requirements.md` (`REQ-…`) is covered by at least one test that names it in a
  comment right above it:

  ```rust
  // covers: REQ-ORDER-003, REQ-BOUND-001
  #[test]
  fn a_lost_frame_is_reported_at_its_samples() { … }
  ```

  The check fails when a requirement has no test, or a test names an id that is not listed.
- **Unit tests** per module, below `#[cfg(test)]` at the end of the file.
- **Every fixed fault leaves a test** that fails without the fix.
- Before a release: mutation testing on `shruti-core` (change the code by machine and see a test fail). Survivors are
  reported, not chased to a percentage. Coverage shows holes; it is not a goal.

## Internal faults

Bad input and failures outside are expected: they are typed refusals and failures, never assertions. A broken rule
inside our own code (a word counted twice, commits out of order) is a bug, and is handled like this:

1. The check is `ensure(holds, "rule-name")`, which returns `InternalFault { rule }`. Checks stay on in release builds.
2. Nothing of the step that found it is committed. The dictation goes back to its last good state, answers this and
   every later command with `Answer::Fault(InternalFault)`, and `Dictation::fault()` names the rule.
3. Only that dictation is affected. The program is never stopped: the host's program is not ours to stop.
4. In tests and in the simulator the same fault fails the run at once and prints the seed.
5. Put checks where state changes. A check that can never fail for any reason is noise.

## Deviations

A deviation is a numbered, reviewed exception to one rule of this standard. It is listed in `docs/deviations.md` with
its id (`DEV-001`), the rule, where, the reason and the risk, and is added only when a review approves it.

`cargo xtask check` reads the list:

- every `#[allow(...)]`, `#![allow(...)]` or `#[expect(...)]` in library code carries its `DEV-nnn` tag in a comment
  on the same line or the line before it;
- a function that calls itself may stay only with a tag on its `fn` line or the line before it;
- every tag used in the code is listed, and every listed deviation is still used; a stale entry fails the check.

Remove a deviation as soon as the code no longer needs it. Tests may use `allow` without a tag.

## Guidelines we follow where they apply

Shruti follows the guidelines below where they apply. It does not claim conformance with any of them. Where they
disagree, this order wins: the 13 guarantees of `DESIGN.md`, then this standard, then the guidelines as adapted here.
A collision not covered here is written down as a deviation.

### NASA/JPL, "The Power of 10"

From G. J. Holzmann, "The Power of 10: Rules for Developing Safety-Critical Code" (2006).

| Rule | How it is applied here |
|---|---|
| 1 Simple control flow, no recursion | No recursion, direct or indirect; the xtask recursion check reports a function that calls itself. Nested data is walked with a list and a depth limit (`FIELD_DEPTH_MAX`). |
| 2 Every loop has a fixed upper bound | Loops run over bounded collections or up to a named limit. The server's long-running loops (the ticker, the listeners, the pumps) end on shutdown and each wait in them has a time limit. |
| 3 No heap use after initialisation | Adapted. Room for sound is bounded when a dictation starts, made as sound needs it (by doubling, never past `kept_sound_ms_max`) and reused; a sound frame allocates nothing in the core unless the room grows (REQ-BOUND-004, REQ-PERF-004). Words and events may allocate up to their limits. |
| 4 Short functions | 40 lines (the rule says 60). |
| 5 Two assertions per function on average | Adapted: `ensure` checks where state changes, returning an internal fault instead of stopping (see [Internal faults](#internal-faults)). |
| 6 Smallest scope for data | Private by default; `pub(crate)` needs a reason; no global state. |
| 7 Check every return value and parameter | `unused_must_use` is an error; `let _ =` on a `Result` is refused; every public function checks its input. |
| 8 Restrict the preprocessor | No macros of our own in the core; derives from `std` only. Feature flags never change behaviour, only which parts are present. |
| 9 Restrict pointers | No `unsafe` and no raw pointers outside `shruti-native`'s LiteRT edge (DEV-004). Trait objects only at the injected boundaries. |
| 10 All warnings on, static analysis every day | Warnings are errors; the whole check runs on every commit, in CI. |

### TigerStyle

From TigerBeetle's TigerStyle. Taken:

- Order of values: safety, then performance, then the comfort of the developer. It fits our first goal, right before fast.
- A limit on everything, and limits checked against each other when settings are checked.
- Explicit sizes; `usize` only for indexing.
- Check both sides: what must be true and what must not. Tests cover valid, invalid and the step from one to the other.
- Check in pairs: the same property in two places, for example an event before it is encoded and after it is rebuilt.
- Names carry unit and qualifier, most important word first.
- State is held once; no copies that can drift apart.
- Options are passed explicitly at the call, not left to a library's default.
- Lines of at most 100 columns. Comments say why, not only what.
- Simulation with a seed as the main proof, faults included.
- No technical debt: what is known to be wrong is put right before the next step, or filed as a GitHub issue.

#### Not taken from TigerStyle

TigerBeetle is a database on machines of its own. Shruti is a library inside other people's programs, with live sound and
foreign models. These rules do not apply here; they are not deviations.

| TigerStyle | Why not here | Instead |
|---|---|---|
| Stop the program when an assertion fails | Guarantee 1: the host's program is not ours to stop | `InternalFault` for that dictation only |
| All memory allocated at startup, none afterwards | Dictations come and go, words vary in length, the model runtime allocates by itself | A limit per dictation and in total; sound room bounded when a dictation starts and made as needed |
| No dependencies at all | Models, network and TLS need proven libraries | None in the core; few and justified elsewhere |
| At least two assertions per function | Fills small functions with noise | Checks where state changes |
| No `usize` | Rust needs it for indexing | Not in events, the encoding or public types |
| Work in batches at the engine's own pace | Live words must not wait for a batch | Each frame is handled when it comes; batches only where no one waits |
| Functions never suspend | Network and models are waited for | True for the core; the server is async, with a time limit on every wait |

If another rule of TigerStyle gets in the way of live speech, it is left out and a line is added to this table. The same
goes for a NASA rule that only makes sense in C.

### MISRA

- **Rust.** MISRA C:2025 Addendum 6 assesses how the MISRA C guidelines apply to Rust. It is a reference for this
  code standard, not a claim: no table of guidelines is kept, and Shruti claims compliance with none.
- **C and C++.** We write no C or C++. `shruti-native` reaches the model runtimes (sherpa-onnx, whisper.cpp, ONNX
  Runtime, LiteRT) through their Rust bindings or their C interface. Those runtimes are third-party software: they run
  in their own process and are listed as third-party parts, not made to conform.
- MISRA text is copyrighted. Our documents refer to guideline numbers only and describe them in our own words; never copy
  guideline text into this repository.
- From MISRA we take its discipline of deviations: numbered, with a reason, a risk and an approval by review, in one list
  the check reads (see [Deviations](#deviations)).

## Commits

- One author per commit. No co-author lines.
- Small steps, each one tested: `cargo xtask check` passes before every commit.
- Give every change in behaviour a test. Attacks on a guarantee go in `crates/shruti-core/tests/guarantees/`.
- Add user-visible changes to `CHANGELOG.md`, and file known faults you do not fix now as GitHub issues.

## Release checklist

1. Update the version and `CHANGELOG.md`; check the open issues.
2. Run `cargo xtask check`, `cargo xtask same` and the simulator with more seeds (`SHRUTI_SEEDS=100000`).
3. Run mutation testing on `shruti-core` and note the survivors.
4. Tag the release (`vX.Y.Z`).
