# Changelog

All notable changes to Symlab Shruti are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `@fhr-den/symlab-shruti-node`: the dictation as a native Node.js addon (napi-rs, crate `shruti-node`), for Node,
  Bun, Deno and Electron without WebAssembly. The same API and `index.d.ts` as `@fhr-den/symlab-shruti`, so
  switching is one import, and the same JSON for the same commands, byte for byte (a parity test compares every
  step). Sound is read in place from the `Int16Array`. Prebuilt for linux-x64-gnu, linux-arm64-gnu, win32-x64-msvc,
  darwin-x64 and darwin-arm64 as optional platform packages `@fhr-den/symlab-shruti-node-<platform>`; elsewhere the
  import throws an `Error` naming the platform and what it tried. The release workflow builds the five and publishes
  them after the WebAssembly package; CI builds and tests the Linux x86-64 addon.
- `shruti-engine-json`: the JSON engine (`Engine`, `SoundFrame`, `check_settings` and the rule placer's
  `rule_answer`, `read_description`, `read_place_wish`) moved out of `shruti-wasm` into a crate of its own,
  shared by `shruti-wasm` and `shruti-node`. `shruti-wasm` re-exports the same names, so its API is unchanged.
- `npm/shruti/dictation.js`: the API over a raw binding, shared by both packages; its JSON methods are one table, so
  a new engine method is one row there. `npm/shruti`'s tests import the package under test from `test/subject.js`
  (`SHRUTI_SUBJECT` picks another).
- Release builds use `lto = "fat"`, `codegen-units = 1` and `opt-level = 3`; the addon is stripped of symbols.
- `Command::PlaceAgain` (JSON `{ kind: "placeAgain" }`): the host asks for a new `place` wish although nothing new was
  heard, for instance after the person moved an item to another field. With a placement under way the new wish
  follows once it is answered, one however often it was asked. It is the event `placeAsked` (tag 21) and a history
  line; with placement off it is ignored, `Ignored::PlacementOff` (`"placementOff"`).
- `Command::AddField { field }` (JSON `{ kind: "addField", field }`): adds a field, or a group with its fields, at the
  end of the layout for the rest of the dictation, without a new start. Checked as the settings check a layout; a
  field the check refuses is `Refused::BadField` (`{ kind: "badField" }`) and changes nothing, and
  `Dictation::check_field` (`dictation.checkField(field)` in JavaScript, `Engine::check_field` in `shruti-wasm`)
  lists every problem. Items keep their places, a placement is asked for, and the event `fieldAdded` (tag 22) holds
  the field, so a rebuild has the same layout. Fields are only added, never removed or renamed. Also
  `Settings::with_field`, `shruti_json::{read_field, field_json}`, `Happened::{PlaceAsked, FieldAdded}`, and in the
  proto `PlaceAsked`, `FieldAdded`, `IGNORED_KIND_PLACEMENT_OFF` and `REFUSED_KIND_BAD_FIELD`. The journal's version
  stays: new tags only, so every journal written before still reads. The hub (`shruti-serve`) does not take the two
  commands from clients yet.
- Spoken changes that are not carried out say why and keep their words: a `NotCarriedOut` event (tag 30) with an
  `UnmadeChange { part, command, reason }`, the reason one of the closed enum `NotCarriedOut`. The board lists them in
  `Board::unmade` (JSON board `changesNotMade`, `{ part, command, reason, waitsFor }`) until their phrase is undone;
  the history has a `NotCarriedOut` entry. New event tags are added after the old ones, so journals of earlier versions
  read as before and the encoding version stays 5.
- A spoken change never reaches past a part that ended not heard or missing: "scratch that", "no, <word>" and
  "change <a> to <b>" after one come back as `TargetUnknown { missing_part }` and wait, their words kept. 0.1.0 changed
  the phrase before the part not heard.
- A spoken change that cannot be carried out for certain says why, with a test for each in English and Bangla: no
  target, several targets ("Left window and right door." / "No, right."), the same value already ("Right window." /
  "No, right."), a decisive word hidden in a longer one. `LanguageDraft::hidden_decisive` (JSON `hiddenDecisive`,
  default none) lists those longer words ("left-to-right", "rightward", "ডানদিকটা", "বামপাশে"; the tested lists are
  in the guide). `LanguageDraft::agreements` (JSON `agreements`) lists phrases of agreement, by default for English
  "that's right", "that is right" and "correct": "No, that's right." is never a change. Both are written behind a new
  bit of the language's `digits_are_decisive` byte only when set, so earlier journals and digests stay the same.
- Every carried-out spoken change of a decisive word is marked to confirm with both readings: the amendment keeps
  what it replaced (`SourceText::was`), `Board::changed_readings()` lists `ChangedReading { source, now, was }` (JSON
  board `changedReadings`), so a page shows "Crack in the right window." with "right (was left)", and the items holding
  the new words are `ToConfirm`, listed in `readiness().to_confirm`.
- A spoken change that means the person's words comes back as `BelongsToPerson { item }` (the person's item, or
  `None` for text they typed in answer), and one that means words a question waits on as `WaitsOnQuestion`; only that
  change is refused, its words stay, everything else stays accepted. A change no longer skips the person's words for
  an older occurrence, and a correction of text the person typed no longer breaks the dictation. Placements stay
  atomic (guarantee 4): a placement that claims a word of an edited item is still refused as a whole, as in 0.1.0;
  the refusal of one claim only applies to spoken changes, because dropping items from a placement would take a
  placement the placer never proposed.
- `Command::LateText { part, text }` (JSON `{ kind: "lateText", part, text }`) gives the text of a part that ended not
  heard or missing: a `LateText` event (tag 31) makes it the part's phrase, the part leaves `readiness().not_heard`, and
  a change waiting on it is carried out on that part, in the same step and journalled. The server does not take it
  from clients yet (`shruti-serve` answers that it is not for clients); the gRPC events carry both new kinds.

- `@fhr-den/symlab-shruti`: `dictation.placeByRules(wish, description)` answers a `place` wish with the rules of
  `shruti-place` (spoken headings, terms, the cursor), run on the dictation's own board in WebAssembly, so a web page
  no longer writes its own placer. The description lists the fields in page order as
  `{ fields: [{ id, title, otherNames, terms }] }`; the answer is the same `placed` answer as the crate's, byte for
  byte, ready for a `result` command. A wrong wish or description throws an `Error` naming every fault. New types
  `PlaceField`, `PlaceDescription`, `RulePlace`, `RulePlacedItem` and `RulePlacedAnswer` in `index.d.ts`.
- `shruti-wasm`: `Engine::place_by_rules`, `rule_answer`, `read_description` and `read_place_wish` behind it, and a
  dependency on `shruti-place`.
- Commands at the end of a phrase: `LanguageDraft::trailing_commands` (JSON `trailingCommands`, default none) lets a
  fixed command also act at the end of a longer phrase, where it is a sentence of its own or stands after a pause of
  300 ms (`command_pause_ms`) in the word times: "Twelve millimetres. Scratch that." Anywhere else, or when a dispute
  meets its words, it stays words. "Scratch that" there takes out its phrase. A command that moves the
  cursor cannot be switched on (the words before it would be placed at the new cursor). New language settings are
  written behind the `digits_are_decisive` byte only when set, so 0.1.0 journals and digests stay the same.
- Tests that corrections never eat findings: "No crack.", "No left window.", "No." (and the same in Bangla with
  "না") stay words; "Crack on the right side." / "No, left." corrects "right". 0.1.0 already behaved so.

- `LanguageDraft::undo_last_sentence` (JSON `undoLastSentence`, default false: the whole part, as in 0.1.0):
  "scratch that" takes back only the last sentence of a part, by its sentence ends and, where given, its word
  times. "The pane is cracked. The frame is loose. Scratch that." keeps "The pane is cracked.". A last sentence the
  person holds, or a question waits on, is not taken alone.

- Digits of every script count as the same when two hearings are compared: "১২" and "12" raise no question
  (all Unicode decimal digits, up to Unicode 16). `LanguageDraft::digit_zero` (JSON `digitZero`, default none: as
  heard) writes the digits of every phrase, of the second hearing's option and of the number rule in one script.
- Spellings that read the same raise no question: letters Unicode writes in two ways (Bengali and Devanagari),
  joiners, and a number word against its digits ("বারো" / "১২"). A word whose compared form is that of a decisive
  word is decisive itself (an equivalent such as "নাই" of "নেই", a number word), so dropping it still asks. A
  tested list for Bangla is in the guide. An equivalence group may now hold two decisive words of the same number
  ("12", "বারো").
- Items in spoken order: `Board::items_in_spoken_order()` and, in the JSON board, `spokenOrder` (the ids of
  `items`, which stay by id). Each item stands by its first heard word, so words chosen in a late answer stand where
  they were said, and every later item stands after an item the person typed on. The guide says how a host reports
  typed text (`Edited`) and where the next item stands; the lab shows the items of a field in this order.

### Changed

- "no, <word>" replaces the decisive word of the phrase before only when it has exactly one: "The left door is not
  open." / "No, right." no longer replaces "not" (0.1.0 took the last decisive word) but says `SeveralTargets`.
  "change <a> to <b>" changes the words only when the newest phrase holding them holds them once.

- With `number_words` set, number words are decisive (they compare as digits): "twelve" / "thirteen" now raises a
  question, as a number must.
- Enums a host or a transport matches on are `#[non_exhaustive]`: `HearFailure`, `HttpSetupError`, `Body`, `Sent`
  (shruti-hear); `ServerMessage`, `ClientCommand`, `Hello`, `Refusal`, `CloseReason`, `SendError`, `JournalError`,
  `RecoveryFault`, `Ask`, `Role` (shruti-server); `Message`, `JobFailure`, `ProtocolError`, `WireError`
  (shruti-native); `DescriptionProblem` (shruti-place); `AiFailure`, `SetupError`, `AnswerFormat` (shruti-place-ai);
  `StartError`, `TlsError`, `GrantError`, `ConnectError`, `ClientFrame` (shruti-serve); `Outcome`, `WavProblem`,
  `RecogniserSection`, `Edit` (shruti-bench). A `match` on them needs a `_` arm.
- Structs that may gain fields are `#[non_exhaustive]`: `Request` and `World` (shruti-hear, built with the new
  `Request::new` and `World::new`, then fields set), `Recovery`, `Description`, `ProfileDescription` and `Observed`
  (shruti-server, `Observed::new` for a host testing its watcher), `WorkerCounts` (shruti-native), `Report`
  (shruti-place-ai).
- `shruti_hear::{contract, fakes}` and `shruti_server::contract` are behind a `contract` feature, for tests.
- `shruti-place-ai` uses `shruti_hear::Secret` instead of a second `Secret` (its `SetupError::BadKey` is gone; a bad
  key is `HttpSetupError::BadKey`); `Secret::reveal` is public. `shruti_place_ai::Question` is now `ModelQuestion`.
- The worker's code (`shruti_native::worker`) and shruti-serve's plumbing modules are `#[doc(hidden)]`: not part of
  the API.

### Fixed

- `shruti-wasm` builds again: the rule placer's messages no longer match `DescriptionProblem` exhaustively, which
  the 1.0 freeze made `non_exhaustive`; a fault it does not know yet is named by its debug form.

- npm types: `Place` includes `{ kind: "instruction" }`, the spoken heading the core already gives.
- JSON settings: `thirdHearing` and `switchLanguageByScript` were documented but refused as unknown keys.
- The danda `।` (U+0964) and double danda `॥` (U+0965) end a sentence like `.`: a decisive word before them no longer
  has to stay with the next word, so `ডান জানালা না। বাম জানালা ভাঙা।` may go to two items without `splitsDecisive`.
  The rule placer (`shruti_place::sentences`) cuts sentences there too, and anchoring treats them as closing
  punctuation. The sentence ends of trailing commands and `undo_last_sentence` already counted them.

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
