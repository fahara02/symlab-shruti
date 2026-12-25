# Changelog

All notable changes to Symlab Shruti are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `@fhr-den/symlab-shruti`: `dictation.placeByRules(wish, description)` answers a `place` wish with the rules of
  `shruti-place` (spoken headings, terms, the cursor), run on the dictation's own board in WebAssembly, so a web page
  no longer writes its own placer. The description lists the fields in page order as
  `{ fields: [{ id, title, otherNames, terms }] }`; the answer is the same `placed` answer as the crate's, byte for
  byte, ready for a `result` command. A wrong wish or description throws an `Error` naming every fault. New types
  `PlaceField`, `PlaceDescription`, `RulePlace`, `RulePlacedItem` and `RulePlacedAnswer` in `index.d.ts`.
- `shruti-wasm`: `Engine::place_by_rules`, `rule_answer`, `read_description` and `read_place_wish` behind it, and a
  dependency on `shruti-place`.
- Board changes since an event (REQ-PERF-002). `shruti-core`: `Dictation::board_changes(since)` gives
  `BoardSince::Changes(BoardChanges { since, seq, items, removed, reading })`, only the items and phrase readings that
  changed after event `since`, or `BoardSince::ReadWhole { seq }` for an event not reached yet (never a partial list).
  `Board::reading_of(parts)` gives the reading of some phrases. `Board::marks` (`Marks`, `Marked`) holds the last event
  that changed each item and phrase. It is written only while events are applied, so replay gives the same.
  `shruti-json`: `board_changes_json`, `board_changes_json_text`. npm: `dictation.boardChanges(sinceSeq)`, the
  `BoardChanges` and `PhraseReading` types, and `BoardView`, which keeps a board up to date from the changes.
- `shruti-json`: `board_json_text`, the board's JSON written straight out; the same bytes as `board_json(..).to_string()`.
- `WordKey` is exported from `shruti-core`.
- docs: how to show later parts while an earlier one is still being heard (javascript.md), and the design of an option
  that emits them at once (design/later-parts.md).
- Measurements: `crates/shruti-wasm/tests/length.rs` (native and through the JSON engine) and
  `npm/shruti/bench/length.js` (through the package) time each phrase at 10, 100 and 300 parts.

### Changed

- The room for sound is a bound, not a reservation (REQ-PERF-004). A dictation used to set aside all of
  `kept_sound_ms_max` when it started (19.2 MB for 600 s). The room is now made as sound comes, by doubling, never past
  the bound, and blocks given back are reused first. A frame allocates only when the room grows (REQ-BOUND-004 says so
  now). Frames past the limit are still refused.
- Release builds use `lto = "fat"`, `codegen-units = 1` and `opt-level = 3`, and the WebAssembly build uses
  `wasm-opt -O3` in place of `-Oz`. Panics still unwind: `shruti-hear` catches a recogniser that panics.

### Fixed

- Reading the board cost words times phrases (REQ-PERF-001). `Board::reading` scanned every source for answers at
  every word of every phrase. That made `board()` (with its JSON) and the rule placer quadratic: at 300 phrases a page
  paid about 220 ms a phrase through the npm package. The answers are now indexed once. `board()` gives the same bytes
  as before (a golden digest from 0.1.0 checks it) and is written straight out, not built as JSON values first.
- `Dictation::events_after` (npm `events(afterSeq)`) finds its start by halving, not by a scan from the first event
  (REQ-PERF-003).
- npm types: `Place` includes `{ kind: "instruction" }`, the spoken heading the core already gives.

## [0.1.0] - 2026-12-25

The first version.

### Added: the parts

- `shruti-core`: a dictation as a pure state machine (below).
- `shruti-place`: a rule placer (spoken headings become instructions, terms, the cursor) and strict anchoring of a
  model's values to heard words: "-5" never matches "5", and a value heard twice is shown to confirm.
- `shruti-hear`: the `Recognise` interface with a contract suite any recogniser can run, a `Driver` that does a
  dictation's wishes, and `HttpRecogniser` (feature `http`) for Whisper-style transcription services, with word times
  and an idempotency key.
- `shruti-hear`: `HttpJsonRecogniser` (feature `http`), set up rather than written for any server that takes a WAV
  file and answers JSON: raw or multipart body, language, key header, fixed fields per recogniser and per language, a
  repeated word list, and dot paths into the answer (words joined from pieces, kept only when they are the text's
  words; confidence from a log-probability without floating point). Config kind `http-json` in the server.
- Silence and short words: an empty answer ends the part at once and asks nobody else; a recogniser's `shortest_ms`
  keeps shorter parts from it. When the client's cut says a voice was heard (`voiced`, default true), such a part is
  not heard (`TooShort`, `EmptyAnswer`) and keeps the dictation from being ready, so a short "no" never vanishes.
  A recogniser may mark its answer provisional. Encoding version 5.
- The server sends the core's readiness to every client (`readiness` message); the console shows it instead of
  working out its own.
- `shruti-native`: local models (sherpa-onnx, whisper.cpp, ONNX Runtime, and TensorFlow Lite / LiteRT loaded at run
  time) in a supervised worker process; a crash, abort, hang or garbled answer comes back as a result and the worker
  is restarted. English-only models serve English only unless told otherwise.
- `shruti-place-ai`: placers that ask Claude or an OpenAI-compatible model where words go. The model answers with
  word numbers; a value nobody said is dropped and counted; a fallback hands the words to the rules.
- `shruti-bench`: measures recognisers on recorded clips, counting wrong and dropped decisive words on their own, and
  suggests an order per language.
- `shruti-json`: the JSON forms, shared by the browser package and the server.
- `shruti-server`: a transport-neutral hub. Several clients per dictation with roles, default deny, resume from any
  event, a journal with expiry and crash rebuild, totals across dictations, a bounded queue per client, and a contract
  suite for transports. The protocol is `proto/shruti/v1/shruti.proto`, with the same messages as JSON.
- `@fhr-den/symlab-shruti`: the core as WebAssembly for browsers, with a JSON interface.
- The Tape Room: a lab page where a local model hears you in the browser and the engine fills three forms. Press ▶ on
  a slip to hear what was said (the page's own copy, kept in the tab for a few minutes); see whether the form is
  ready to sign; read the dictation as a plain history; correct by voice.

### Added: shruti-core

- Spoken corrections from patterns in the language's settings: "no, <word>" replaces the last decisive word of the
  phrase before, "change <a> to <b>" the last occurrence of `a` in the recent phrases, both by heard words that keep
  their place (event `Corrected`); "next row" and "go to <name>" move the cursor (spoken names per field and language).
- Field words: a hearing's word list adds the words of the field in focus written in the language's scripts.
- `third_hearing`: a decisive dispute is put to a third recogniser; its question names the option two of three agree on
  (`Question::recommended`).
- `switch_language_by_script`: an answer in another language's script has its part heard again in that language.
- `Dictation::readiness()`: what still stands between a dictation and its signature.
- `history(events)`: the event record as a readable history.
- The byte form is version 4.
- Doubt shown, not hidden: a second hearing by another recogniser; a disagreement on a decisive word (a side, a
  negation, a number) becomes a question; items that touch an open question name it and stay to confirm; answers keep
  the place of the words they replace.
- No word of its own: placements are spans of heard words; a decisive word stays with the word after it; changes of
  form only by named rules (whole numbers, decimals, units) that the core computes itself.
- Text invented over silence refused: phrases a language lists as invented, and decoding loops.
- Word times: placed words traced to the sound they were said in.
- Spoken commands: "scratch that" takes out the phrase before it.
- After two refused placements, the words left out are shown as "not placed" by the core itself, with the reason.
- `Step.next_deadline`: when to tick, so a host never polls.
- A strict journal decoder: `decode_events` reads the canonical encoding (version 3) back, refusing damaged input.

- `Dictation`: commands in, a `Step` out, with numbered events, wishes for the world outside, live words, notes and the
  failures met on the way. No clock, thread, input, output, `unsafe` or dependency.
- Settings as drafts and checked types: `SettingsDraft`, `LanguageDraft`, `RecogniserDraft`, `LayoutDraft`,
  `FieldDraft` and `LimitsDraft` become `Settings` through `Settings::check`, which reports every problem at once as a
  `SettingsProblem`. Every default and its allowed range is in `defaults`.
- Units as types of their own: `Samples`, `SampleOffset`, `SampleRate`, `PartNo`, `TimeMs`, `DurationMs`, `Seq`,
  `Revision`, `Epoch`, `WishId`, `ItemId`, `QuestionId`, `RecogniserNo`, `Permille`, `AmendmentNo`.
- Sound at the door: frames numbered by part and offset; doubled frames count once, swapped frames fill their holes,
  lost sound is reported at its exact samples as a `Gap`, or refused with the expected offset when the client keeps its
  sound. A part that never arrives is a `Missing` event.
- Ordered commit: every part ends exactly once, in the order spoken, as `Phrase`, `NotHeard`, `Discarded` or `Missing`,
  whatever order results come in.
- Recognition: recognisers tried in the order set per language, each with its own budget inside a budget per part.
  Answers are checked for length, word count, control characters and foreign script before they count. Word lists are
  sent only with parts of their own language.
- Doubt shown: fallback text is provisional, low confidence is marked, and a missing second hearing marks a phrase
  unchecked. A second hearing that differs in a decisive word raises a `Question`.
- Live words, re-read after a set amount of new sound; a word stands still once two readings in a row agree on it.
- Placement and word accounting: a placer proposes spans, never text; the core builds the text, checks every span and
  refuses a wrong placement as a whole. Every heard word is in exactly one place after every step (`Tally`). Items have
  an owner; what the person edited or typed is never changed, and a stale placement is refused.
- Undo, edits, answers to questions, language changes, cursor focus, pause, unpause and stop.
- Limits on sound, parts, part length, gaps, words, items, spans, questions, events and every wait. Reaching one is a
  typed answer.
- Rebuild after a crash: `Dictation::rebuild` replays the events; wish ids carry the rebuild's number, and a note tells
  the client which sound to send again.
- A canonical event encoding that starts with its version (`ENCODING_VERSION`), and an FNV-1a digest.
- Internal faults: a broken rule of the core's own is an `InternalFault` that commits nothing of its step and ends only
  that dictation.
- Privacy: `Debug` of heard text, sound and frames shows lengths only.
- The thirteen guarantee attack files, the seeded simulator, numbered requirements with a trace from requirement to
  test, and `cargo xtask check`, which runs format, clippy, tests and the code standard's own checks.

[Unreleased]: https://github.com/fahara02/symlab-shruti/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/fahara02/symlab-shruti/releases/tag/v0.1.0
