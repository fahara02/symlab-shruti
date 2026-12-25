# Changelog

All notable changes to Symlab Shruti are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Headings misheard: a phrase that, as a whole and said alone, is close to a field's spoken name in its language
  (`FieldDraft::names`) but not equal to it ("Sommery." for "Summary") raises a question of the new kind
  `QuestionKind::NearHeading` (JSON `"nearHeading"`), option 0 the words as heard, option 1 the name; never a silent
  guess. While it is open, every engine item holding words said after it names the question in `disputes` and is
  shown to confirm; choosing the name makes it the phrase's words and everything is placed again. A second hearing
  that wrote the name exactly settles it with no question. A phrase with a decisive word the name lacks ("Not
  cracked.", "No.", "Left."), a name inside a longer sentence and the exact name stay text.
- Setting `LanguageDraft::near_heading_permille` (JSON `nearHeadingPermille`): how far, in letter edits per
  thousand letters, such a phrase may be from the name; 0 to 500, 0 never asks, default 300, measured on a table of
  misheard headings and ordinary short answers (`recognition/heading.rs`). Left out, it takes the default, so 0.1.0
  settings load unchanged.
- `shruti-place`: the rule placer shows a phrase waiting in a `NearHeading` question as not placed, to confirm, and
  routes the sentences after it to confirm until the next heading.
- More spoken commands, fixed phrases set per language as before, several phrases per command:
  `VoiceCommand::NewLine`, `NewParagraph` and `FullStop` (JSON `"newLine"`, `"newParagraph"`, `"fullStop"`) are text
  commands: their words stay and the item holding them gets a form of the new rules `Rule::NewLine`,
  `Rule::NewParagraph`, `Rule::FullStop`, so its text shows `\n`, `\n\n` or a full stop joined to the word before,
  with the words said as the source. `StopDictation` (`"stopDictation"`) is a `spoken` event the host acts on;
  `NextField` and `PreviousField` (`"nextField"`, `"previousField"`) move the cursor in page order, as a `focusSet`
  event. The rule placer sends a text command where the sentence before it went.

- Every question kind has the same shape: JSON questions (and `asked` history entries) carry `text`, the words to
  show (option 0), beside `options`; `Question::text()` in Rust; `QuestionBase` in `index.d.ts`. A page may ignore an
  unknown event or wish kind, never a question.

### Changed

- Phrases are compared with marks that combine with a letter (vowel signs, hasanta, nukta) as letters, so a closing
  hasanta is no longer cut off; a closing full stop or danda (`।`, `॥`) is still punctuation (`normal_form`).
- Encoding version 6: a language carries its near-heading limit. Journals of version 5 still read; their languages
  read with the limit at 0, as they ran.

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
