# API review for 1.0

This review decides what the 1.0 release freezes. It goes through each published crate at 0.1.0,
names its public items, and gives each one a decision:

- **freeze**: stays as it is; changing it later needs 2.0.
- **non_exhaustive**: add `#[non_exhaustive]` before 1.0, so a later release can add a variant or
  a field without breaking hosts.
- **hide**: make it `pub(crate)`, or `#[doc(hidden)]` when a sibling crate needs it.
- **feature**: keep it, but only behind a cargo feature.
- **rename**: give it another name before 1.0.

The facts behind it: at 0.1.0 **no public type in the workspace carries `#[non_exhaustive]`**.
Every public enum can be matched exhaustively, and every struct with public fields can be built
with a struct literal. So adding a variant (such as a new voice command or question kind, which is
being written now) or a field (such as a new language setting) would be a breaking change after
1.0. Every change below is breaking now; after 1.0 it could only come with 2.0.

How to read "host-matched": a type the host gets from the engine and is expected to `match` on:
events, answers, wishes, failures, notes, questions, voice commands, refusals and errors. These
are the types where `#[non_exhaustive]` matters most.

## The breaking changes 1.0 needs

These are listed in the order they should be made. Each one is breaking at the type level, but
none changes behaviour or wire format.

1. **`#[non_exhaustive]` on every host-matched enum in `shruti-core`**: `EventKind`, `Answer`,
   `Ignored`, `Refused`, `AnswerFault`, `PlacementFault`, `Failure`, `Note`, `Wish`, `WishFailed`,
   `Happened`, `QuestionKind`, `VoiceCommand`, `Rule`, `NotHeardReason`, `SettingsProblem`,
   `DecodeError`, `Change`, `Owner`, `WordState`. This set includes the two enums the in-flight
   work adds variants to: `QuestionKind` (near-miss heading question) and `VoiceCommand`
   (new voice commands). Struct-like variants that the core *emits* and that may gain a field
   (`EventKind::Rebuilt`, `Undone`, `Edited`, `Answered`, `Stopping`, `Finished`,
   `LeftNotPlaced`, `Spoken`, `Corrected`, `DecodeError::*`, `SettingsProblem::*`) also get
   `#[non_exhaustive]` on the variant.
2. **`#[non_exhaustive]` on the host-built enums whose variants hosts only construct**:
   `Command`, `WishAnswer`, `Reply`, `Place`, `Source`, `Script`, `FieldShape`, `Certainty`. Only
   the enum, not the variants: hosts must still be able to write `Command::Cut { .. }`. A new
   command or answer kind is then a minor release.
3. **`#[non_exhaustive]` on the core's output structs** (hosts read their fields; only the core
   builds them): `Event`, `Step`, `Phrase`, `NotHeard`, `Missing`, `Doubt`, `Gap`, `Stretch`,
   `HearWish`, `LiveWish`, `PlaceWish`, `LiveWords`, `Question`, `Item`, `Placement`, `Form`,
   `HistoryEntry`, `Readiness`, `Tally`, `SourceText`, `Matched`, `InternalFault`, `Durable`.
4. **`#[non_exhaustive]` on the setting drafts**: `SettingsDraft`, `LanguageDraft`, `LimitsDraft`,
   `LayoutDraft`, `FieldDraft`, `RecogniserDraft`, and in other crates `HubSettings`,
   `DescriptionDraft` (`shruti-place`), `CuttingHints`. These grow with almost every feature (the
   text-rules work adds language settings now). Hosts still write `SettingsDraft::default()` and
   set fields; what stops working is the struct literal with `..Default::default()`, which the
   sibling crates use today (`shruti-server`'s contract fixture, `shruti-serve`'s profiles, tests),
   so those call sites change in the same commit.
5. **Hide the core's internals**:
   - `Dictation::arm_fault_for_tests`: behind a `fault-injection` feature (the guarantee tests turn
     it on), or at least `#[doc(hidden)]`. A host must never call it.
   - `Board`'s mutating methods (`add_phrase`, `withdraw`, `ask`, `answer`, `correct`,
     `apply_changes`) and its public fields: `pub(crate)`, with read methods kept. Hosts get
     `&Board` and should not be able to build or change one. The same for `Items`, `Sources`,
     `Durable::apply` and `Durable`'s fields (read through methods or keep `#[non_exhaustive]`).
   - `ensure`: `#[doc(hidden)]` (it is the core's own rule check).
   - `Encode` and `Decode`: seal them (a private supertrait), so no type outside the core can claim
     to be part of the journal encoding. `Encoder`, `Decoder`, `decode_events`, `fnv1a` and
     `ENCODING_VERSION` stay public: `shruti-server` writes journal records with them.
6. **`#[non_exhaustive]` on the host-matched enums of the other crates**:
   - `shruti-hear`: `HearFailure`, `HttpSetupError`, `Body`, `Sent`.
   - `shruti-server`: `ServerMessage`, `ClientCommand`, `Refusal`, `CloseReason`, `SendError`,
     `JournalError`, `RecoveryFault`, `Ask`, `Role`, `Hello`.
   - `shruti-native`: `ProtocolError`, `WireError`, `JobFailure`, `Message`.
   - `shruti-place`: `DescriptionProblem`.
   - `shruti-place-ai`: `AiFailure`, `SetupError`, `AnswerFormat`.
   - `shruti-serve`: `StartError`, `TlsError`, `GrantError`, `ConnectError`, `ClientFrame`.
   - `shruti-bench`: `Outcome`, `WavProblem`, `RecogniserSection`, `Edit`.
   - `shruti-json`: `JsonProblem` (struct) gets `#[non_exhaustive]`.
7. **`#[non_exhaustive]` on the structs other crates hand to hosts or implementers**:
   `shruti_hear::Request` (a recogniser reads it; new request fields are likely),
   `shruti_hear::World` (with a `World::new(recognisers, clock)` constructor added first, since
   hosts build it), `shruti_server::{Recovery, Description, ProfileDescription, Observed}`,
   `shruti_native::WorkerCounts`, `shruti_place_ai::Report`.
8. **Shrink `shruti-serve`'s surface**: 28 public modules, most of them the server's own plumbing.
   Keep public: `app` (starting a server), `config` (`check`, `Plan`, `JournalPlan`,
   `ListenerPlan`), `served` (`ServeOptions`, `Served`, `ServedParts`, `TransportLimits`, `Peer`,
   `Who`), `router`, `access` (`Access`, `Credentials`, `Identify`, `LOCAL_PRINCIPAL`), `link`
   (the client: `Link`, `ConnectError`), `metrics::Metrics`, `exposition::MetricsSnapshot`,
   `proto::v1` (the generated messages and client, useful to callers) and `proto::DESCRIPTOR`.
   Make `pub(crate)` (or `#[doc(hidden)]` where a test needs them): `connection`, `demo`,
   `duplex`, `grpc`, `guard`, `histogram`, `http`, `json` (except `ClientFrame` if kept for
   clients), `json_recogniser`, `listen` internals, `log`, `pages`, `placers`, `profiles`,
   `proto::events`, `proto::messages`, `pump`, `ticker`, `worlds`.
9. **Hide `shruti-native::worker`** (`#[doc(hidden)]`; it is the worker binary's code, with
   `arguments`, `engines`, `isolate`, `serve`, `ServeError`). Keep `protocol` and `wire` public:
   a third-party worker speaks them.
10. **Move test doubles behind features**: `shruti_server::contract` (fixture and suite) behind a
    `contract` feature; `shruti_hear::{contract, fakes}` behind a `contract` feature too. A
    recogniser crate turns it on in `[dev-dependencies]`; hosts never compile them.
11. **Rename**: `shruti_place_ai::Secret` is a second type with the same name and purpose as
    `shruti_hear::Secret`. Re-export `shruti_hear::Secret` from `shruti-place-ai` instead of
    defining its own. `shruti_place_ai::Question` collides in name with `shruti_core::Question`
    (a host that imports both preludes gets a clash): rename it `ModelQuestion`.
12. **`shruti-json`'s reading helpers**: `reader::{Object, elements, whole_value, text}` and
    `shapes::{unknown_kind, unknown_name}` are the crate's own tools that `shruti-serve` borrows.
    `#[doc(hidden)]` them, so 1.0 freezes the JSON shapes and the `read_*`/`*_json` functions,
    not the helpers.

Everything not listed is frozen as it is.

### Status

- Done on the `v1-readiness` branch: changes 6 to 11, with these details. `JsonProblem` waits for change 12, with the
  other `shruti-json` changes. `World::new`, `Request::new` and `Observed::new` were added so hosts and tests still
  build them. shruti-serve's plumbing modules are `#[doc(hidden)]` rather than `pub(crate)` (its binary and tests use
  them); `listen` (`listen::serve`) and `ticker` (`ticker::run`) stay public, since a host embedding the router needs
  them. Unifying `Secret` made `shruti_hear::Secret::reveal` public, as a placer in another crate sends the key.
- Changes 1 to 5 and 12 are **decided against** for 1.0, after trying them: marking the core's enums
  `#[non_exhaustive]` forces `_ =>` arms in every Symlab crate that matches them (about 65 places in shruti-json,
  shruti-place and the tests, before the crates further down). The code standard denies wildcard arms in library code
  (`clippy::wildcard_enum_match_arm`), and for a reason: today a new event or question kind does not compile until the
  JSON writer, the placer and the server say what it is. With wildcard arms a new kind would leave as an "unknown"
  value without anyone deciding it: a silent fault, which Shruti exists to prevent.
- **The 1.x policy instead:** the JSON and npm surface is additive (new kinds may appear; a host ignores event and
  wish kinds it does not know, never question kinds, which all carry `text` and `options`). The Rust enums of
  `shruti-core` stay exhaustive: a new variant comes only with a new major version, so the compiler keeps forcing
  every crate to handle it. `cargo semver-checks` holds this in CI.
- The outer crates' changes 6 to 11 stay as made: their enums are errors and messages a host matches with a fallback
  anyway, and no Symlab crate needs to match them exhaustively.

## Per crate

### shruti-core

The table of contents is `src/lib.rs`. Units are freeze unless named.

| Item | Kind | Host-matched | non_exhaustive at 0.1.0 | Decision |
|---|---|---|---|---|
| `TimeMs`, `DurationMs`, `SampleOffset`, `Samples`, `SampleRate`, `PartNo`, `Seq`, `Revision`, `Epoch`, `ItemId`, `QuestionId`, `AmendmentNo`, `RecogniserNo`, `WishId` | unit newtypes / struct | no | n/a | freeze (public `.0` is the design) |
| `Permille` | newtype with checked `new` | no | n/a | freeze |
| `Clip`, `Spoken` | newtypes | no | n/a | freeze |
| `InternalFault` | struct | read by hosts | no | non_exhaustive |
| `ensure` | fn | no | n/a | hide |
| `Durable` | struct, 16 pub fields | read | no | non_exhaustive; `apply` hidden |
| `Happened` | enum | **yes** (history) | no | non_exhaustive |
| `HistoryEntry`, `history` | struct, fn | read | no | non_exhaustive / freeze |
| `Dictation` | struct, private fields | no | n/a | freeze; `arm_fault_for_tests` behind a feature |
| `Readiness` | struct | read | no | non_exhaustive |
| `Decode`, `Encode` | traits | no | n/a | seal |
| `Decoder`, `Encoder`, `ENCODING_VERSION`, `fnv1a`, `decode_events` | types, fns | no | n/a | freeze |
| `DecodeError` | enum | **yes** | no | non_exhaustive (enum and variants) |
| `Proposal`, `ProposedItem`, `WordTime` | structs built by placers and recognisers | no | n/a | freeze (built with literals) |
| `WishAnswer` | enum built by hosts | matched by the core | no | non_exhaustive on the enum only |
| `WishFailed` | enum | **yes** (in failures) | no | non_exhaustive |
| `Command` | enum built by hosts | no | no | non_exhaustive on the enum only |
| `Focus`, `Frame` | structs built by hosts | no | n/a | freeze |
| `defaults` | module of constants | no | n/a | freeze |
| `Event` | struct | read | no | non_exhaustive |
| `EventKind` | enum | **yes** | no | non_exhaustive (enum and struct-like variants) |
| `CommandPattern`, `Form`, `ProposedForm` | structs | read / built by placers | no | `Form` non_exhaustive; others freeze |
| `Rule` | enum | **yes** | no | non_exhaustive |
| `VoiceCommand` | enum | **yes** | no | non_exhaustive (new commands are being added) |
| `Certainty`, `Place`, `Owner` | enums | **yes** (items) | no | non_exhaustive |
| `Change` | enum | **yes** | no | non_exhaustive |
| `Item`, `Placement` | structs | read | no | non_exhaustive |
| `Language`, `normal_form` | struct (private fields), fn | no | n/a | freeze |
| `LanguageDraft` | struct, 14 pub fields | no | no | non_exhaustive (grows with text rules) |
| `FieldDraft`, `LayoutDraft`, `LimitsDraft` | draft structs | no | no | non_exhaustive |
| `FieldId`, `Layout` | newtype, checked struct | no | n/a | freeze |
| `FieldShape` | enum | yes | no | non_exhaustive |
| `Answer` | enum | **yes** (every step) | no | non_exhaustive |
| `AnswerFault`, `PlacementFault` | enums | **yes** | no | non_exhaustive |
| `Failure` | enum | **yes** | no | non_exhaustive |
| `Ignored`, `Refused` | enums | **yes** | no | non_exhaustive |
| `Matched` | struct | read | no | non_exhaustive |
| `Phrase`, `Doubt`, `Gap`, `Missing`, `NotHeard`, `Stretch` | structs | read | no | non_exhaustive |
| `NotHeardReason` | enum | **yes** | no | non_exhaustive |
| `SettingsProblem` | enum | **yes** | no | non_exhaustive (enum and variants) |
| `Question` | struct | read | no | non_exhaustive |
| `QuestionKind` | enum | **yes** | no | non_exhaustive (near-miss heading question is being added) |
| `Reply` | enum built by hosts | no | no | non_exhaustive on the enum |
| `Recogniser`, `RecogniserDraft` | checked struct, draft | no | no | draft non_exhaustive |
| `Script` | enum | yes | no | non_exhaustive (more scripts will come) |
| `Settings`, `SettingsDraft` | checked struct, draft | no | no | draft non_exhaustive |
| `LiveWords`, `Note`, `Step` | structs, enum | **yes** (`Note`) | no | all non_exhaustive |
| `HearWish`, `LiveWish`, `PlaceWish` | structs | read | no | non_exhaustive |
| `Wish` | enum | **yes** | no | non_exhaustive |
| `Source` | enum | yes | no | non_exhaustive |
| `Span`, `WordRange` | structs built by placers | no | n/a | freeze |
| `Tally` | struct | read | no | non_exhaustive |
| `Board` | struct with pub fields and mutators | read | no | fields and mutators `pub(crate)` |
| `Items`, `Sources` | structs | read | no | mutators `pub(crate)` |
| `SourceText` | struct | read | no | non_exhaustive |
| `WordState` | enum | yes | no | non_exhaustive |

Types in private modules (`VoiceAction`, `Resolution`, `AskState`, `Admitted`, `Hearing`, `Work`,
`Stepper`, `PartSound`, `SoundStore`, ...) are `pub` but unreachable from outside, so they are not
part of the API and need no decision.

### shruti-json

| Item | Decision |
|---|---|
| `board_json`, `command_json`, `read_command`, `wish_answer_json`, `event_json`, `problems_json`, `read_settings`, `settings_json`, `history_json`, `readiness_json`, `answer_json`, `failure_json`, `live_words_json`, `note_json`, `step_json`, `parse`, `JS_INTEGER_MAX` | freeze (the JSON they write is pinned by `tests/wire_json.rs`) |
| `command::{read_answer, wish_failed_json}`, `event::{voice_command_json, item_json, question_json}`, `settings::limits_json`, `step::{wish_json, answer_fault_json, placement_fault_json}`, `shapes::*_json`, `shapes::read_*` | freeze; re-export from the root so the modules can be hidden later |
| `JsonProblem` | non_exhaustive (fields read through methods) |
| `reader::{Object, elements, whole_value, text}`, `shapes::{unknown_kind, unknown_name}` | hide (`#[doc(hidden)]`; `shruti-serve` uses them) |

No enums of its own. The JSON `kind` tags are the host-matched part: hosts parsing JSON must
ignore unknown kinds; `docs/javascript.md` should say so before 1.0.

### shruti-hear

| Item | Decision |
|---|---|
| `Recognise`, `Place`, `Clock` traits | freeze |
| `Request` | non_exhaustive (implementers read it) |
| `Heard`, `HeardTimed` | freeze (implementers build them) |
| `HearFailure` | **host-matched**, not non_exhaustive: non_exhaustive |
| `refuse_empty`, `WISHES_PER_CALL_MAX` | freeze |
| `Driver` | freeze |
| `World` | add `World::new`, then non_exhaustive |
| `SystemClock`, `FakeClock`, `RulePlace` | freeze |
| `contract::{check, ContractInput, ContractBreak, DEADLINE_SLACK_MS}`, `fakes::*` | feature `contract` |
| `http` feature: `HttpRecogniser`, `HttpSettings`, `HttpJsonRecogniser`, `HttpJsonSettings`, `AnswerPaths`, `Field`, `Secret`, constants | freeze |
| `HttpSetupError`, `Body`, `Sent` | non_exhaustive |

### shruti-place

| Item | Decision |
|---|---|
| `RulePlacer` | freeze |
| `anchor`, `Anchored`, `Value` | `Anchored` non_exhaustive; others freeze |
| `Description`, `Field`, `FieldDescription` | non_exhaustive (read) |
| `DescriptionDraft` | non_exhaustive |
| `DescriptionProblem` | **host-matched**: non_exhaustive |
| `PHRASE_WORDS_MAX`, `Word`, `free_words`, `sentences` | freeze |

`assemble`, `route`, `Routed`, `RouteContext`, `spans_of` are in private modules: not API.

### shruti-place-ai

| Item | Decision |
|---|---|
| `AiPlacer`, `Model`, `Fallback`, `AI_BUDGET_DEFAULT_MS`, `SCHEMA_NAME` | freeze |
| `Report` | non_exhaustive |
| `Question` | rename `ModelQuestion` (clashes with `shruti_core::Question`) |
| `AiFailure` | **host-matched**: non_exhaustive |
| `anthropic`: `AnthropicModel`, `ANTHROPIC_*` constants | freeze (feature `anthropic`) |
| `openai`: `OpenAiModel`, `CHAT_COMPLETIONS_PATH` | freeze (feature `openai`) |
| `AnswerFormat` | non_exhaustive |
| `ModelSettings`, constants | freeze |
| `SetupError` | non_exhaustive |
| `Secret` | rename: re-export `shruti_hear::Secret` instead |

### shruti-native

| Item | Decision |
|---|---|
| `NativeRecogniser`, `WorkerCommand`, `Supervision` | freeze |
| `WorkerCounts` | non_exhaustive |
| `protocol::{Message, HearJob, DetectJob, SpeechSpan, Header, encode, decode, read_header, read_body, PROTOCOL_VERSION, MAGIC, HEADER_BYTES, BODY_BYTES_MAX}` | freeze (bytes pinned by `tests/wire_golden.rs`) |
| `protocol::{Message, JobFailure, ProtocolError}`, `wire::WireError` | non_exhaustive |
| `wire::{read_message, write_message}` | freeze |
| `worker` (and `arguments`, `engines`, `isolate`, `serve`, `ServeError`) | hide |

### shruti-server

| Item | Decision |
|---|---|
| `Hub`, `HubParts`, `Worlds`, `Session`, `Caller`, `Authorise`, `DenyAll`, `Observe`, `Unobserved`, `IdSource`, `CountingIds`, `RandomIds`, `DictationId`, `ID_CHARS_MAX`, `SharedClock`, `WallClock`, `Notify`, `Journal`, `MemoryJournal`, `FileJournal`, `Record`, `journal::read_back`, `ClientMessage`, `Profile` | freeze |
| `ServerMessage`, `ClientCommand`, `Hello` | **host-matched** (transports match them): non_exhaustive |
| `Refusal`, `CloseReason`, `SendError`, `JournalError`, `RecoveryFault` | **host-matched**: non_exhaustive |
| `Ask`, `Role` | matched by every `Authorise`: non_exhaustive |
| `Recovery`, `Description`, `ProfileDescription`, `Observed` | non_exhaustive |
| `HubSettings`, `CuttingHints` | non_exhaustive |
| `contract` | feature `contract` |

### shruti-serve

The crate is first of all the `shruti-server` binary. Keep the embedding API listed in change 8
and hide the rest. Of what stays, `StartError`, `TlsError`, `GrantError`, `ConnectError` and
`ClientFrame` get `#[non_exhaustive]`; `Plan`, `ServeOptions`, `TransportLimits` and
`ServedParts` get it too, as their fields grow with config keys.

### shruti-bench

The crate is first of all the `shruti-bench` binary; its library exists so the binary can be
tested. Freeze `run`, `Manifest::parse`, `Bench::check`, `Report`, `Row`, `Hearing`, `language`;
`Outcome`, `WavProblem`, `RecogniserSection`, `Format` and `align::Edit` get `#[non_exhaustive]`;
`align`, `score`, `entrants` and `wav` helpers get `#[doc(hidden)]`.

### shruti-wasm (npm `@fhr-den/symlab-shruti`)

Not on crates.io (`publish = false`); its API is the JavaScript one in `docs/javascript.md`, and
its JSON is `shruti-json`'s, pinned by `crates/shruti-json/tests/wire_json.rs`.

## Formats frozen with 1.0

- Journal bytes: `ENCODING_VERSION` 5, pinned by `crates/shruti-core/tests/wire_journal.rs`
  (a fixed dictation's bytes, and 0.1.0 journals that must keep decoding).
- JSON shapes: pinned by `crates/shruti-json/tests/wire_json.rs`.
- Native worker protocol: `PROTOCOL_VERSION` 1, pinned by
  `crates/shruti-native/tests/wire_golden.rs`.
- gRPC: `proto/shruti/v1/shruti.proto` (package `shruti.v1`): add fields only, never renumber.

## Keeping it

`cargo semver-checks` runs in CI against the release on crates.io (the `semver` job in
`.github/workflows/supply-chain.yml`). After 1.0 it fails a pull request that breaks the API
without a major version step.
