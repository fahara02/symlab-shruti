# Changelog

All notable changes to Symlab Shruti are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.1.1] - 2026-12-31

### Fixed

- Packaging. The 1.1.0 release reached crates.io only for `shruti-core` and `shruti-server`: the
  crates added in 1.1 (`shruti-tula`, `shruti-nighantu`, `shruti-setu`,
  `shruti-sankshep-sidecar`) were missing from the release's publish list, and
  `shruti-sankshep-sidecar`, which `shruti-serve` depends on, was marked not to be published. So
  `shruti-serve` and everything after it, and every npm package, did not go out. 1.1.1 publishes
  them all; the code is the same as 1.1.0. Use 1.1.1.

## [1.1.0] - 2026-12-31

### Upgrading

- Speaker turns are new and off: nothing changes unless a hub built with the cargo feature `kantha` has `[kantha]` in
  its config. Then every session gets a new message, `speakers`, after each phrase. Clients of this release keep it
  (`Session.speakers`, the browser package's `onSpeakers`); an older client hands it to `onMessage` like any message
  it does not know, so a page that refuses unknown kinds must be updated first. A recogniser's `diarize` (and an
  `http-json` recogniser's `answer.word_speaker`) needs `[kantha]`.
- `shruti_server::ServerMessage` gained `Speakers` (it is `#[non_exhaustive]`), `shruti_hear::Recognise` gained
  `hear_diarized` with a default that gives no turns, and `ScribeSettings`, `DeepgramSettings` and `HttpJsonSettings`
  gained builders (`with_diarize`, `with_diarize_model`, `with_word_speaker`); nothing existing changed.
- The cargo features `kantha` of `shruti-serve` and `shruti-tula` take Kantha 1 from crates.io (`kantha-core`,
  `kantha-client`), built with its 1.0 builders (`Evidence::new().with_…`, `MergeSettings::default().with_…`,
  `DerSettings::default().with_…`).

- Sankshep, the compressed sound path, is new in this release. It uses the Opus codec. It is
  **off by default everywhere and gated**: leave it off until the gate in `docs/sankshep.md` has
  passed with real recognisers (Tula on the benchmark clips at 24 and 32 kbit/s, a WER rise of at
  most 0.5 pp, no drop in key-term recall). Nothing changes unless a hub sets
  `[sankshep] enabled = true` and a page sets the browser package's `sankshep` option.
- `shruti_hear::Request` gained the optional `compressed` sound (`Request::new` leaves it `None`).
  `shruti_setu::Provider` gained `accepts`, with a default of PCM only.
- A browser package of this release says `segment` on the cut (or discard) of the first part after a device change, a
  lost microphone or a gap (Ison 1.4's marks), which a hub older than this release refuses as an unknown key: ship the
  hub first, or set `segmentMarks: false` in the browser package while older hubs are in use. With it off the parts
  are still cut at the marks and a gap is still a missing part; only the why is not sent. With Ison 1.3 no mark comes
  and nothing changes.
- A browser package of this release sends every discard with its part's `partStart`, `length` and `why`, which a hub
  before 1.1.0-rc.8 refuses: ship the hub first, or set `discardRanges: false` in the browser package while older hubs
  are in use; each discard then says its part only, as before.
- The hub keeps what it holds for a replaced speaker beside the dictation's journal, never in it (see Added); the
  journal's records are unchanged. Going back to an older hub during a hold only loses the hold: its parts are cut at
  what arrived or `missing` as they were before holds were kept; the journal is read as always, never refused or
  deleted. A host's own `Journal` keeps no hold unless it implements the new `keep_hold` and `hold` (both have
  defaults that keep nothing).
- The hub keeps a dictation's details and the host's ack beside its journal (`<id>.journal.meta`,
  `<id>.journal.acks`; see Fixed), never in it. Going back to an older hub reads every journal as before and only
  loses them (as before this release); a hub of this release removes what an older one left beside a journal it
  deleted. A host's own `Journal` keeps them only if it implements the new `keep_beside` and `beside` (and `tidy`),
  which have defaults that keep nothing. `DictationStatus` gained `profile` and `notes`; `Hub` gained
  `open_unattended_noted`, `note`, `owner_of`, `on_news` and `news_count`.
- `shruti_serve::proto::v1::Hello` gained the optional `hands_over` and `traceparent`, and `ServerEnvelope`'s message
  the `HandingOver` variant: code that builds a `Hello` by its fields adds them (`None`). On the wire both are
  optional, so older gRPC clients and hubs work as before.
- A browser package of this release says `handsOver` in every speaker hello, which a hub older than this release
  refuses as an unknown key: ship the hub first, or set `handOver: false` in the browser package while older hubs are
  in use. Older clients keep working with this hub: a speaker that does not say `handsOver` is replaced at once, as
  before.
- `shruti_serve::Plan` is now `#[non_exhaustive]` and gained the `admin` and `nadi` fields. It
  was always made by the config check, never by hand; code that built or fully destructured it
  must use the check instead.
- Ship the hub before the browser package. A hub older than this release ends the session on
  the new `lostOnDevice` command (and refuses a cut carrying `rehomedFrom`). While older hubs are
  still in use, set `journal.reportLost: false` in the browser package: that is the bridge
  setting until every hub is updated.
- The journal's `bytesMax` and `ageMaxMs` are none unless given: no unconfirmed row is dropped
  by default any more, and the quota governs storage. Set them to keep the old dropping.
- Cutting is unchanged unless a profile sets `voicedRule: "share"`; `skip_silent` on a setu
  recogniser is off unless set.
- SIGTERM and SIGINT now drain the server before it stops (up to `drain_grace_seconds`, default
  20, for hearings under way): give a supervisor's stop timeout at least that much more than
  before. Old clients see `goAway` as an unknown message and the close that follows, and
  reconnect as they always did.
- `shruti_serve::app::run` takes a channel of stop signals (`mpsc::Receiver<()>`: the first
  drains, the second stops at once) in place of a stop future; `Started::shutdown` is unchanged.
- Silence is no longer an empty phrase. A part cut with `voiced: false` whose answer is empty
  ends as `notHeard` with the new reason `unvoiced` (with its `start` and `length`); a host that
  read empty phrases as silence reads that instead. Journals written before read as they were; a
  reader older than this release refuses a journal holding the new ending or a `fromUnvoiced`
  phrase by its tag.

### Changed

- Parts without a voice (a cut with `voiced: false`) are heard with no word list, neither the
  profile's words nor the host's key terms: a list on silence is how a recogniser comes to
  "hear" its terms there. Silence (an empty answer, a part too short for every recogniser, or a
  part not asked about) ends as `notHeard` with the reason `unvoiced` (core
  `NotHeardReason::Unvoiced`, gRPC `NOT_HEARD_REASON_UNVOICED`) and its range, never as a
  phrase; it is not in `readiness.notHeard` and keeps nothing from being ready. Words written for
  such a part are a phrase marked `fromUnvoiced: true` (core `Phrase::from_unvoiced`, gRPC
  `Phrase.from_unvoiced`), so a host can show them as doubtful. New: `HearWish::voiced`,
  `Request::voiced`, `shruti_hear::HearUnvoiced` and `World::hear_unvoiced`, and a profile
  setting of the hub, `hearUnvoiced = "ask" | "skip"` (`"ask"` by default; `"skip"` asks no
  recogniser about such a part).
- `shruti-cut` and its JavaScript port (`npm/shruti-browser/src/cut.js`): each cut gives `voiced_frames` and `frames`
  (`voicedFrames`, `frames` in JavaScript), the 20 ms frames judged a voice and all its frames. A new opt-in policy
  field `voiced_rule` (`VoicedRule`, JavaScript `voicedRule`): `"any"`, the default, keeps today's cuts and `voiced`
  (any one frame a voice); `"share"` makes a cut `voiced` only when speech-like, at least one frame in twenty a voice
  (`speech_like`, `speechLike`), and merges silence: while the open part is not speech-like it is not cut at a pause,
  but grows until a voice starts (cut `lead_in_ms` before it, when at least `min_part_ms` lies before) or until
  `hard_max_ms`, with the new why `silence` (`CutWhy::Silence`). So under `"share"` a stretch of silence or room noise
  becomes few parts, none voiced, instead of one part every `min_part_ms`. New policy field `lead_in_ms` (`leadInMs`,
  default `LEAD_IN_MS_DEFAULT` = 100, at most 500 and `min_part_ms - 20`, refused as `PolicyError::LeadIn`). `Cut`
  gains two fields, `CutWhy` a variant and `CutPolicy` two fields. Vectors gain the counts, per-case policy overrides
  (`"policy": {..}`), five cases under `"share"` and two under `"any"` (REQ-CUT-004, REQ-CUT-005).

### Added

- **Speaker turns** (`docs/protocol.md`, "Speakers"), with Kantha, the family's speaker separation library, at the
  hub's edge (shruti-core never sees them; cargo feature `kantha`, off by default; `[kantha]` in the config):
  - After each phrase, every session gets `{ kind: "speakers", speakers: { part, speaker, turns: [{ fromWord, toWord,
    speaker, confidence }], people: [{ speaker, role, enrolled }] } }`, worked out by the dictation's Kantha resolver
    from the cut's `label` (the host's button, which wins), the recogniser's own speaker turns and, with
    `[kantha] command`, Kantha's supervised sidecar. Speaker numbers never change within a dictation. Not numbered
    and not journalled; the hub keeps the last of each part (4096 at most) for a session that attaches. gRPC leaves
    it out for now.
  - A phrase never waits for its speakers: the hub's watcher only queues each phrase for the speakers' desk, a part's
    sound goes to the sidecar's bounded queue or nowhere, and a sidecar that is missing, busy or failing gives no
    turns at once; the desk waits for a sidecar's answer at most `budget_ms`.
  - Recognisers' own speaker labels, passed through, off unless asked for per recogniser: `scribe` with
    `diarize = true` (`diarize=true`, each word's `speaker_id`), `deepgram` with `diarize = true` and
    `diarize_model` (`latest` by default; each word's `speaker` and `speaker_confidence`), `http-json` with
    `answer.word_speaker`; Setu's router passes the answering member's turns through. New in shruti-hear:
    `SpeakerTurn`, `Diarized`, `Recognise::hear_diarized`, `turns_of_labels`, `turns_fit`.
  - In shruti-server: `ServerMessage::Speakers`, `Speakers`, `WordTurn`, `Person`, `Hub::speakers` (never waits:
    `Delivered::Busy` for a dictation busy hearing) and `Hub::downgrade` (`WeakHub`).
  - The client keeps the last speakers of each part (`Session.speakers`, with typings); the browser package passes
    them to the page (`DictationHandle.onSpeakers`, `speakers()`), and a tab that attaches gets those its worker kept.
  - Tula scores diarization: `shruti_tula::diarization` (cargo feature `kantha`) is kantha-core's DER and RTTM
    (`der_of_rttm`), and its JavaScript port (`parseRttm`, `der`, `derPermille`, `derPlus` in `npm/shruti-tula`) gives
    the same numbers on the same RTTM files and vectors (`crates/shruti-tula/tests/der`).
  - Maya's scenario S21 (on both hubs): the scripted recogniser says who spoke each word, the page labels some parts,
    and the real hub's sidecar fails at once with a 30 s budget; every phrase has its speakers after it, a label is
    one speaker everywhere, numbers never change, a viewer attaching later gets them, and nothing waits. The real hub
    for Maya is built with `--features kantha` (a hub without it skips S21).
  - `cargo xtask check` lints and tests the code behind the feature (`kantha clippy`, `kantha serve tests`,
    `kantha tula tests`).

- Sankshep (gated, off by default; `docs/sankshep.md`). On a weak link, or when unconfirmed sound
  piles up, a browser may send a whole part as Opus packets that Ison encoded once on the device.
  - The hub takes such a part only with `[sankshep] enabled = true`, which it advertises as
    `sankshep: true` in every welcome.
  - The hub decodes the packets in a supervised sidecar process, `shruti-sankshep-sidecar`, a new
    crate. The sidecar links libopus 1.6.1 through `opus` and `opusic-sys`, behind its `libopus`
    feature, so no C runs in the hub and libopus is not in shruti-core. The hub restarts it with a
    budget and backoff, enforces a deadline per part, isolates its crashes, and refuses a sidecar
    that names another decoder than `pinned`.
  - The engine gets the decoded samples as an ordinary `sound`. A part the hub cannot decode is
    refused (`sankshep not decoded`), and the client sends it again as PCM.
  - The packets are kept as received, never re-encoded. `forward_sound` posts a Sankshep part as
    its Ogg file, with `Shruti-Compressed-Sha256` and `Shruti-Sound-Sha256`. Its phrase carries
    `compressedSha256` beside `soundSha256`.
- Per-recogniser `accepts` (`["pcm16", "ogg-opus"]`). A Sankshep part's Ogg file goes straight to
  a recogniser whose endpoint's documentation lists Ogg Opus, and every other recogniser gets the
  decoded samples. The defaults come from the providers' current documentation
  (`docs/sankshep-providers.md`): `scribe` (batch) and `deepgram` (pre-recorded) take both
  formats; Scribe realtime, Soniox and OpenRouter take PCM only.
- shruti-browser: the `sankshep` option, `true` or `{ backlogMs, weakLink, force,
  encodeTimeoutMs }`, off by default.
  - With a hub whose welcome says `sankshep: true`, a part may go whole as Opus packets that
    Ison's capture worker encoded at the part's cut. The codec is chosen per part at its first
    sample, on a weak link or a growing backlog.
  - The packets are kept sealed in a `sankshep` journal row beside the part's PCM. They are sent
    again unchanged after a reconnect and moved by a re-home. A part never goes both ways.
  - If Ison cannot encode in time, or the hub answers `sankshep not decoded`, the part goes as PCM.
    The last part at a stop always goes as PCM.
- Maya: S20 sends Sankshep parts through a short drop and a re-home with zero loss, on both hubs.
  The fake hub takes Sankshep with a fake lossless codec, and the real hub decodes it through a
  fake decoder sidecar.
- Tula: `sankshep-gate`.
  - It encodes WAV clips with ffmpeg (libopus) at 24 and 32 kbit/s and decodes them back.
  - It scores the recogniser it is given on the original and on each copy. It reports WER, CER and
    key-term recall per clip and overall, with their changes in percentage points.
  - It passes when the WER rises by at most 0.5 pp and key-term recall holds.
  - It keeps no clips and calls no recogniser itself.

- Ison 1.4's capture marks in `npm/shruti-browser` (`docs/host-api.md`, Capture segments), feature-detected, so Ison
  1.3 behaves as before. A `deviceChange` (another device, or a new sample rate) or a `micLost` cuts the open part at
  the mark's exact sample, and the next part starts at the very next sample; a `gap` (dropped render quanta, clock
  drift) cuts there too, leaves one part number for the lost samples, never sent, and starts the next part after them,
  so the hub reports that part `missing` with its range (reported loss: readiness and P6). Nothing is padded or
  spliced. The first part after a mark says why on its cut or discard, `segment: { after, why?, samples?,
  sampleRate? }`, kept in the journal and sent again the same; the hub validates it, takes it off before the engine,
  and adds it to the part's phrase, `notHeard` or `discarded` event, in sessions and the committer's pull. `processing`,
  `processingForced` and the hints (`clipping`, `tooQuiet`, `noWakeLock`) reach the page through
  `onCaptureMark`; a forced setting shows in the speaking state as `processingForced`, a lost microphone as `micLost`.
  Hints never cut. With Ison 1.4 a track's end no longer stops the capture by itself: Ison ends it, or waits for
  `switchTrack`. The wake lock is Ison's own (held while recording, released at stop; `noWakeLock` when refused). New
  option `segmentMarks` (default true); new counters `marks`, `markSkew` and `gapSamples` in `stats()`. Maya gains S17
  (a microphone lost mid-part), S18 (a device change with a new rate) and S19 (dropped render quanta), on both hubs; its
  capture can play Ison 1.4's marks, its fake hub echoes `segment` and says a missing run's `from` and `to` as the core
  does, and its accounting can allow exactly the losses a scenario reports (REQ-ISON-001 to REQ-ISON-007).
- The hold for a replaced speaker survives a crash or a restart of the hub (`docs/protocol.md`, Handing over). The hub
  keeps the hold beside the dictation's journal, never in its records (`Journal::keep_hold` and `Journal::hold`; the
  file journal writes `<id>.journal.hold` to a temporary file, syncs it and renames it over the one before), in a
  versioned form, and removes it when the hold ends or is released and with the journal. A new hub holds the kept hold
  again, from the first part not committed, until the same moment on its clock, and numbers later leases after the
  held one; the replaced speaker that comes back with its lease sends what it kept
  as before, so zero loss holds across a crash too. If it never comes back the held parts end when the hold would have;
  a held part whose sound came only before the crash is missing with them, as no journal holds sound. Before, a hold
  was work in hand and its parts became `missing` once the new speaker's parts came after a crash. Maya: the fake hub
  keeps the hold over a kill and a restart, and the new scenario MD-crash kills the hub during the hold and brings the
  first device back 30 s after the takeover. REQ-SERVER-037 to 039, REQ-MAYA-011.
- gRPC: the hello carries the optional `hands_over` and `traceparent` (`Hello.hands_over`, `Hello.traceparent`), as the
  WebSocket hello's `handsOver` and `traceparent`, and the server envelope carries `HandingOver { wait_ms }`
  (`ServerEnvelope.handing_over`), so a gRPC speaker hands over as a WebSocket one does and its trace is kept.
  REQ-SERVE-062.

- Lossless speaker takeover between devices (`docs/protocol.md`, Handing over). A speaker that says `handsOver` in its
  hello and is taken over is sent `handingOver { waitMs }`; it stops, sends the rest of its sound (its look-back and
  anything in flight, its open part cut where it ends) and leaves, and only then is the new speaker welcomed, numbering
  after everything the old one sent. When the old speaker has not left after 1.5 s (offline, frozen, gone), the hub
  holds its open part, up to three parts after it and the sound it may still have for the resume time (the core's new
  `Command::Reserve`), welcomes the new speaker after them and closes the old session as replaced. The replaced speaker
  that comes back with its lease sends what it kept under its own part numbers and samples; the held parts it did not
  send are discarded. Held parts that never come are `missing` when the hold ends, in readiness too. shruti-browser
  hands over on `handingOver` and comes back with what it kept (option `handOver`, default true); shruti-client sends
  `handsOver` again on reconnects; `Observe::handed_over` tells a host's watcher whether the wait ran out. Maya: the
  fake hub leads handovers as the real hub, and scenario MD-offline covers a first device gone at the takeover and
  back 30 s later. REQ-SERVER-033 to 036, REQ-SERVE-061, REQ-SANCHAY-015, REQ-MAYA-010.

- Nadi, the telemetry (`shruti-serve`, `shruti-hear`, the browser package and the client; `docs/nadi.md`,
  REQ-NADI-001 to REQ-NADI-011). A hello may carry a W3C `traceparent` (or, over HTTP, the header of
  `POST /v1/sessions`); one that does not fit is ignored. The hub derives its own span and sends it as `traceparent`
  to HTTP recognisers (new `HttpRecogniser::set_trace` and `TraceSource` in `shruti-hear`), the vocabulary hook and the
  sound sink, and gives it on every commit in the committer's pull. A speaker may send `{ kind: "stats", seq, ... }`
  over its session: answered by the hub itself (`taken`, `alreadyHad`, `notAllowed`), counted in the metrics and
  pulled once as `deviceStats`. The budgets P1 to P17 the hub can measure or is told are new series on `GET /metrics`
  with fixed bucket bounds (`shruti_click_to_first_frame_ms`, `shruti_speech_to_live_words_ms`,
  `shruti_part_end_to_saved_ms`, `shruti_back_to_resumed_ms{side}`, `shruti_samples_missing_total`,
  `shruti_duplicates_*_total`, `shruti_frame_handling_us`, `shruti_restart_to_resumed_ms`,
  `shruti_consent_withdrawn_to_stopped_ms`, `shruti_live_words_*_total`, the devices' gauges and counters,
  `shruti_resident_bytes`), with an optional bounded `site` label (`[nadi] site`). Typed alerts (P6 samples lost,
  P7 duplicates passed, P13 restart over 5 s) are logged, counted (`shruti_alerts_total{budget}`) and pulled as
  `alert`. `POST /v1/admin/duplicates` takes the committer's duplicate counts. An optional OTLP/HTTP JSON export of
  the metrics and of a span per heard part (`[nadi.otlp]`, off by default) uses the HTTP client already in the build.
  New public items: the module `shruti_serve::nadi`, `Metrics::with_nadi` and `Metrics::nadi`,
  `config::NadiPlan` and `Plan::nadi`, `Spool::keep_traced`, `HttpHooks::vocabulary_traced`. The browser package
  takes `nadi: { traceparent, stats }`, both off by default; the client sends a hello's `traceparent` again on its
  own resumes. Ship the hub first: an older hub ends the session on `stats` and refuses a hello with `traceparent`.
- Graceful drain and fast resume (`shruti-server`, `shruti-serve`, the clients). On SIGTERM or SIGINT, or
  `POST /v1/admin/drain` with an optional `{ graceMs }`, the server drains: `/readyz` answers 503 at once (`/healthz`
  stays 200); a new session or dictation is refused as `draining` with `retryAfterMs` (`Refusal::Draining`,
  `REFUSAL_KIND_DRAINING` with `retry_after_ms`, HTTP 503 with `Retry-After`, the admin open 503); every session gets
  `goAway { retryAfterMs }` as its last message (`ServerMessage::GoAway`, `ServerEnvelope.go_away`,
  `CloseReason::Draining`; WebSocket closes with 1012 after it); hearings under way get `[server]
  drain_grace_seconds` (default 20) to end so their phrases are journalled; then the listeners stop, the journal is
  held a moment and the process exits with 0. A second signal exits at once with the journal held. New metrics
  `shruti_draining`, `shruti_drain_seconds`, `shruti_ready_seconds`; the start logs how long rebuilding the journals
  took and when it was ready (twenty dictations: about 60 ms). `Hub::drain`, `Hub::draining`, `Hub::busy`,
  `Hub::with_journal_held`; `app::run` takes a channel of signals, `Started::until_drained` drains in process.
  `@fhr-den/symlab-shruti-client` comes back to the same URL after `goAway` or a `draining` refusal, after
  `retryAfterMs`, without counting a failure (`session.failures`), so shruti-browser keeps its device journal and
  sends it again. Maya scenario S16, drain and restart, measures P13 (drain to the first sound the restarted hub
  takes) against 5 s (REQ-SERVER-031, REQ-SERVE-058 to 060, REQ-SANCHAY-014, REQ-MAYA-009).
- `shruti-serve`: a `discard` command may say the part's range and why, `partStart`, `length` (samples, above 0,
  `partStart + length` within u64) and `why` (`"silent"`: judged silent under `voicedRule: "share"`; `"short"`: a tail
  too short to hold words). The hub takes them off before the engine reads the command (its commands, events and
  journal do not change), refuses a bad one with 400 by name (`message.command.partStart`, `.length`, `.why`), keeps
  them as the part's marks and adds them to the part's `discarded` event for every session and in the committer's pull
  (`GET /v1/admin/commits`). A bare `{ kind: "discard", part }` still works. `docs/host-api.md` gains "Every sample
  accounted for": phrases, notHeard, discarded ranges and missing parts cover all of a dictation's samples
  (REQ-SERVE-056).
- `shruti-browser`: every discard says `partStart`, `length` and `why` (`"silent"` or `"short"`); the discard's journal
  row keeps them, so it is sent again the same after a reconnect, a reload or a re-home. New types `DiscardWhy` and
  `DiscardedMarks` (REQ-SANCHAY-013).
- `shruti-hear`: `World::listen`, a live pass fed with each part's sound as it arrives (trait `Listen`,
  `LiveSound`). The driver gives it every frame the dictation took and the cuts, and answers the core's readings of
  live words from it; nothing of the record path waits on it.
- `shruti-serve`: streaming recognisers for the live pass, `kind = "scribe-realtime"` and `kind = "soniox"` (key from
  `key_env`, optional `model`, `address`, `keyterms_max`, `daily_seconds`, `tenant_daily_seconds`; `live = true`
  required). Each open part is heard by a `shruti_setu::LiveFeed`; the kill switch and the daily budget stop it; new
  series `shruti_live_streams_opened_total`, `shruti_live_stream_failures_total`, `shruti_live_dropped_ms_total`.
- `shruti-serve`: a phrase's sound identity (`docs/host-api.md`). Every phrase event of a heard part carries
  `soundSha256`, the lowercase hex SHA-256 of the part's samples as heard (16-bit little-endian, no header), the same
  for the same samples in any dictation; a cut may say `rehomedFrom: { dictationId, part }`, validated and refused by
  name, which comes back in the part's phrase. Both are in the committer's pull too. Forwarded sound gains the header
  `Shruti-Sound-Sha256` with the same digest; `Shruti-Sha256` (of the WAV body) is unchanged. New API:
  `marks::sound_sha256`, `marks::RehomedFrom`, `Marks::heard`, `ConfigWorlds::with_marks` and
  `Served::with_marks` (the marks made before the hub, shared with the worlds); `PartMark` gains `rehomed_from` and
  `sound_sha256`; `Marks::keep` keeps a digest the hub already has.
- `shruti-browser`: when it re-homes, the cut of every moved part says `rehomedFrom`, where that part was first cut;
  it is kept on the journal's cut row (`mark.rehomedFrom`), so it survives a reload, and a second re-home keeps the
  first origin. Types `PhraseMarks` and `RehomedFrom`.
- `@fhr-den/symlab-shruti-maya` (`npm/shruti-maya`), Maya, the seeded fault simulator: it runs the browser engine's
  scenarios of `docs/maya-scenarios.md` (S1 to S15, S4h and tests for the fault matrix) against a fake hub and the
  real `shruti-server`, with a fault proxy (cut, stall, delay, reset), hub kill and restart on its journal, an
  emulated browser in Node.js running the engine's own modules (tabs, shared or dedicated workers, Web Locks,
  IndexedDB, page hide and show, crash and hang), synthetic speech and a scripted recogniser. Every draw comes from
  the seed; a red result prints `seed=<n> scenario=<id>`. `node npm/shruti-maya/bin/maya.js --hub both --profile
  fast` runs in CI and before every release (`docs/maya.md`). Node.js built-ins only.
- `shruti-nighantu`, Nighantu the term matcher, and its JavaScript twin `@fhr-den/symlab-shruti-nighantu`: given
  recognised text and a list of terms (`Lexicon::new`, ids, aliases), `Lexicon::find` proposes the spans that are
  probably a misheard term, with candidates scored in permille by layer (exact, folded, edit distance over Bengali-aware
  units, a Latin sound key, Bengali to Latin transliteration). It never rewrites the text; the same lexicon and text
  give the same proposals whatever the order of the terms; limits are refused with `NighantuError`; the port is checked
  against `crates/shruti-nighantu/tests/vectors.json`. Numbers, patterns of counts (`1+0+1`) and units after a number
  (`DEFAULT_UNITS`, more with `Lexicon::with_units`) are never matched loosely and come with the nearest proposal as
  `attached`; `Term::prior` and `FindSettings::prior_band_permille` rank candidates of the same span.
- `shruti-browser`: Sanchay, the device journal, with keys and a quota (`docs/host-api.md`, "The browser client's
  device journal"); importable on its own as `@fhr-den/symlab-shruti-browser/sanchay`. Each recording is sealed under
  its own AES-GCM key with a fresh nonce per row; recording keys are kept wrapped by a non-extractable per-person
  wrapping key made at first use in IndexedDB. New `rotateKey()`, `signOut({ discard? })` (refused with `unsentKept`
  while anything is unsent) and `storageState()`; `onJournal` hears `keyLost`, `evicted`, `quotaLow`, `quotaFull`,
  `quotaOk` and `ephemeralStorage`; option `quota` (`softRatio`, `softBytes`, `hardBytes`, `everyMs`); tab state
  `quotaFull`; error codes `unsentKept` and `quotaFull` with `error.detail`; drop reason `discarded`. A lost key is told
  once to the app and to the hub (`lostOnDevice`) before the unreadable rows go.
- `shruti-serve`: the `lostOnDevice` command (`part`, `last`, `why`, `bytes`), a speaker's report of parts lost on its
  device; the hub answers it itself over WebSocket and HTTP and the committer's pull gives it once as
  `{ kind: "lostOnDevice", dictationId, tenant, onBehalfOf, part, last, why, bytes }`. New module `device_lost`,
  `Served::device_lost`, `duplex::Read::Reply` and `pump::Control::Reply`.

- `shruti-browser`: option `discardRanges` (default true), the bridge for hubs before 1.1.0-rc.8 (see Upgrading).
- `shruti-browser`: the subpath export `@fhr-den/symlab-shruti-browser/worker` (the worker file; `./worker.js` stays),
  and the README section "Bundlers and Content-Security-Policy": the directives a host needs and why, Vite and
  webpack notes, how to serve the worker yourself, and why no cross-origin isolation is needed. A Vite production
  test (`test/vite-csp/`, run with `SHRUTI_VITE_CSP=1`) builds a page with this package and Ison, serves it under a
  strict policy and records in headless Chromium through the shared and the dedicated worker, with zero violations.

### Fixed

- `shruti-server`, `shruti-serve`: the committer's long poll (`GET /v1/admin/commits?waitMs=`) could give a
  dictation's first phrase seconds late. It looked again every 200 ms, and each look waited for the dictation's lock,
  which a recogniser holds while it hears a part; the part after the first phrase was already being heard, so the
  look waited for that hearing (3 to 7 s with the scripted recogniser) while the session had the phrase within
  milliseconds. Now the host reads a dictation's events and owner from a view the hub keeps as it journals them,
  never waiting for the dictation, and the hub tells a waiting poll of new events in any dictation (also one opened
  after the poll began) the moment they are journalled (`Hub::on_news`).
- `shruti-server`, `shruti-serve`: a dictation rebuilt after a restart lost what the host gave it at open and since,
  and the host's ack. The hub kept the owner, the profile, the label, the grants given since the open and the trace only
  in memory, and the host's ack too, so after a restart on `[journal] keep = "files"` every commit (old and new) said
  `tenant: null` and `onBehalfOf: null`, the admin list said `profile: ""` with no tenant, person or label, the
  committer's pull started again from seq 1, the rebuilt dictation's owner no longer counted for its limits, and grants
  were forgotten (a grant taken back too). Now the dictation's details (owner, profile and the host's notes: the
  label, the grants and the trace) are kept beside its journal before its first record and whenever a note changes,
  and the host's ack whenever it moves on: `<id>.journal.meta` and `<id>.journal.acks`, each written to a temporary
  file, synced, renamed and the folder synced, as the hold is. A restart reads them back: the commits and the admin
  list show every field again, the pull goes on after the last ack (unacked events come again, acked ones never), and
  the grants answer before the authorise hook again. The journal's records are unchanged.

- `shruti-hear`, `shruti-setu`, `shruti-serve`: a recogniser provider's refusal of its key can be told apart from an
  outage. A 401 or 403 was filed as `unavailable`, the same as no connection, with nothing logged, so a host could not
  tell a bad or expired key from a network failure. `HearFailure` (non-exhaustive) gains `Auth { status }` (401, 403),
  `Quota { status, retry_after_s }` (402, 429, with the provider's `Retry-After`), `Rejected { status }` (any other
  4xx) and `Tls` (a TLS handshake that failed); only no connection, a name not found, a time-out and 5xx stay
  `Unavailable`. One reading for every maker, `HearFailure::of_http_status`: the HTTP and JSON recognisers, Scribe,
  Deepgram, OpenRouter, and the Scribe Realtime and Soniox handshakes and messages. The core sees `Auth`, `Quota` and
  `Rejected` as `refused`, `Tls` as `unavailable`; no part is dropped for any of them.
  The hub counts `shruti_hearings_total{outcome="refused"}`, the engine's fault as
  `shruti_recogniser_faults_total{kind="hearingFailed",why="auth"}` (or `quota`, `tls`, `rejected`), and every failure,
  a router's members under their own names, in the new `shruti_recogniser_failures_total{recogniser,why,status}`. It
  logs one `recogniser-failing` line per recogniser and reason (the first at once, then at most one a minute with the
  count), never a key, header, address or sound, and raises a Nadi alert (`budget: "recogniserAuth"`, `why: "auth"`)
  while a recogniser fails on its key. A `setu` router sets a member that refused its key aside at once for
  `auth_cool_down_seconds` (600 by default; `RouterSettings::setting_aside_on_auth`) and one whose quota is used up for
  its `Retry-After` (at most an hour), for every dictation's router through the shared spend book
  (`SpendBook::set_aside`, `aside`, `take_back`; `Health::aside_for`), and asks the next member. `docs/server.md`
  says the binary checks certificates against the system's CA store, so a slim container image must install
  `ca-certificates` (without it every provider fails as `why="tls"`).
- `shruti-browser`: bundlers. The default worker URL is now written inside `new SharedWorker(new URL(…,
  import.meta.url), …)` and `new Worker(new URL(…, import.meta.url), …)`, where Vite and webpack 5 look for workers.
  Before, it was held in a variable first, so a production build copied `src/worker.js` as a plain file and its
  imports did not resolve. `workerUrl` works as before; the shared worker keeps its name, `symlab-shruti-v1`.
- The demo page (https://fahara02.github.io/symlab-shruti/) is rebuilt around one idea: a New Year card with a name
  and a wish, and one button. Say your name, pause, say your wish; the words write themselves onto the card, and a
  finished card can be kept as a picture drawn in the browser. The other options sit behind a quiet `more` link.
  Starting the microphone is fixed where it went wrong: the page made Ison's audio context at load, before any press,
  and resumed it only after the model download (Firefox warned that it was prevented from starting; Safari refuses
  such a context), and it asked for a 16 kHz context, which a browser may refuse to connect to a microphone of
  another rate (Ison 1.4 makes the device rate its default for that reason).
  The context is now made inside the press at the device's own rate (Ison's worklet converts to 16 kHz), the capture
  starts as soon as the microphone is allowed, and every failure (refused, blocked, busy or missing microphone, no
  AudioWorklet, a model that does not download, a start that times out) is said in plain words with what to do.
  The prepared clips (passages of a novel) are replaced by two synthesized samples that say a name and a wish
  (`site/tools/make-samples.sh`, Piper).
- `shruti-serve`: P13 (restart to the first resumed frame) is timed only for the dictations the hub rebuilt from its
  journal at its start, each once, by its own first resumed frame. Before, the first resumed frame of any dictation
  took it: a speaker attaching again after a takeover or a tab handing over, long after a start that had rebuilt some
  dictation nobody came back for, recorded the time since the start and raised a false `P13` alert.
- `shruti-browser`: a speaking tab whose capture stops sending frames for 250 ms (with no `micLost`, muted or ended
  track, or stopped audio context) counts as gone even while it still holds its Web Lock, so a renderer frozen or
  crashed through DevTools (`Page.crash`), which may keep its lock, shows `speakerGone` to the other tabs within the
  0.5 s budget instead of after the 3 s heartbeat. This gone is soft: the dictation pauses at its exact sample, but the
  tab is not told to stop, and when its frames come back (a capture worker that only stalled) with nobody else
  speaking, the dictation goes on by itself from the next sample; only the heartbeat, a freed lock or another speaker
  stops it for good. A worker whose own look comes late (a long task, clamped timers, a sleep) judges no capture for
  the heartbeat's span. Maya's S8 freezes a speaker tab with its locks held and needs `speakerGone` within 0.5 s, and
  stalls a live one 400 ms, which must go on with nothing lost.
- `shruti-browser`: `openShrutiBrowser` passes `segmentMarks` and `shedPreviewsAtBuffers` to the worker; before,
  `segmentMarks: false` did nothing.
- `shruti-browser`, tabs and workers: a speaker page hidden into the back/forward cache (or closed) is told to stop its
  capture before the worker forgets the tab, so it lets its microphone go. Where there is no SharedWorker,
  `close()` ends the dedicated worker without an error (after its sends, bounded); a plain `speak()` while the hub has
  the speaker elsewhere is refused as `speakerElsewhere`; a tab or device the hub replaced shows `replaced` (not
  `speakerGone`) and joins again as an editor; the next speaker waits for the replaced capture's last rows, sends what
  the device journal keeps first and numbers its parts after them and after the hub's; when a speaker tab's worker
  goes, a speaker tab still there sends the rows it left. The journal seals only under recording keys its own worker
  made, and keeps another worker's new key while its first row is sealed.
- A speaker's welcome carries `nextPart` and `nextPartStart` (`shruti-server` `ServerMessage::Welcome::next`, core
  `Dictation::next_free`): a speaker that takes over goes on after every part the hub has seen.
- `shruti-browser`: a refused `speak()` (`speakerElsewhere`, `micElsewhere`, `quotaFull`, `ended` …) still reads the
  capture port it was handed and answers its end as drained at once, so the page's `stop()` of that capture no longer
  waits for Ison's drain timeout.

### Changed

- `shruti-browser`: `journal.key` is optional and only opens rows an older version sealed under it; new rows use
  Sanchay's own keys. The IndexedDB database is upgraded in place to version 2 (stores `keys`, `wraps`, `meta`, and an
  index on rows); rows of version 1 are kept and read as before, or reported as `keyLost` without the old key.
- `shruti-tula` and `@fhr-den/symlab-shruti-tula`: numbers as digits, opt-in. `Normaliser::numbers(Numbers::Digits)`
  gives a `Normalisation` that rewrites numbers in digits or in English or Bengali words as canonical ASCII digits on
  both sides before scoring ("twenty-five", "25", "২৫" and "পঁচিশ" are all `25`; "two hundred and five" `205`,
  "one point five" `1.5`, "1,500" `1500`, "দুই হাজার পাঁচশ" `2500`, "সাড়ে তিন" `3.5`, "দেড়শ" `150`); units and
  ordinals are left; whole numbers only, bounded (`MAX_NUMBER_WORDS`). The scorers take any `Normalise` (a
  `Normaliser` as before, or a `Normalisation`); `Normaliser` and its defaults are unchanged. In JavaScript the
  setting `numbers: "keep" | "digits"`, and `tula --numbers digits`.

## [1.0.0] - 2026-12-26

### Added

- `dictation.afterTyped(typed, said, code?)` in both npm packages (and `Engine::after_typed` in shruti-engine-json): what goes between words a person typed and words said after them, by the language's joining rule.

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

- API policy for 1.x (docs/api-review-1.0.md): the JSON and npm surface is additive; the Rust enums of `shruti-core` stay exhaustive, and a new variant comes only with a new major version, so every crate is forced by the compiler to handle it. The outer crates' error and message enums are `#[non_exhaustive]`.
- "no, <word>" replaces the decisive word of the phrase before only when it has exactly one: "The left door is not
  open." / "No, right." no longer replaces "not" (0.1.0 took the last decisive word) but says `SeveralTargets`.
  "change <a> to <b>" changes the words only when the newest phrase holding them holds them once.

- The room for sound is a bound, not a reservation (REQ-PERF-004). A dictation used to set aside all of
  `kept_sound_ms_max` when it started (19.2 MB for 600 s). The room is now made as sound comes, by doubling, never past
  the bound, and blocks given back are reused first. A frame allocates only when the room grows (REQ-BOUND-004 says so
  now). Frames past the limit are still refused.
- The WebAssembly build uses `wasm-opt -O3` in place of `-Oz`, for speed.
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
- Phrases are compared with marks that combine with a letter (vowel signs, hasanta, nukta) as letters, so a closing
  hasanta is no longer cut off; a closing full stop or danda (`।`, `॥`) is still punctuation (`normal_form`).
- A language's near-heading limit is written behind bit 2 of its `digits_are_decisive` byte, only when not 0;
  the encoding version stays 5, and 0.1.0 journals read (the limit at 0, as they ran) to the same bytes. The golden
  `fixed-dictation.journal` grows by those two bytes (its language has the default limit, 300), and the golden JSON
  of questions gains `text`.

### Fixed
- Reading the board cost words times phrases (REQ-PERF-001). `Board::reading` scanned every source for answers at
  every word of every phrase. That made `board()` (with its JSON) and the rule placer quadratic: at 300 phrases a page
  paid about 220 ms a phrase through the npm package. The answers are now indexed once. `board()` gives the same bytes
  as before (a golden digest from 0.1.0 checks it) and is written straight out, not built as JSON values first.
- `Dictation::events_after` (npm `events(afterSeq)`) finds its start by halving, not by a scan from the first event
  (REQ-PERF-003).
- `shruti-wasm` builds again: the rule placer's messages no longer match `DescriptionProblem` exhaustively, which
  the 1.0 freeze made `non_exhaustive`; a fault it does not know yet is named by its debug form.

- npm types: `Place` includes `{ kind: "instruction" }`, the spoken heading the core already gives.
- JSON settings: `thirdHearing` and `switchLanguageByScript` were documented but refused as unknown keys.
- Words said after words the person typed no longer join a typed sentence silently. Typed "No crack" and said
  "small chip in the left pane" read as one denied sentence. `Language::after_typed(typed, said)` now says what goes
  between them: a space where the typed words cannot end there ("There is no" + "broken glass": one sentence), the
  language's stop where they can ("No crack" + "Small chip ...": `. `; Bangla `। `), or nothing, with the said words
  in an item of their own, where the language has no stop or the evidence disagrees (REQ-JOIN-001, 003). The same
  holds in Bangla: typed "বাম জানালায়" and said "কোনো দাগ নেই।" are one sentence (the case ending needs its
  predicate); typed "না" or "নেই" and a said finding are two.
- Two spoken sentences cut apart by a part's end without a stop no longer run into one. The rule placer cut every
  part off at its end and then joined neighbouring sentences of one field into one item, so "A crack in the left
  lower" and "The right frame is loose." read as one sentence, while a real continuation ("the left lower" + "lobe
  is clear.") was routed alone. Now a part goes on the sentence before only where that cannot end or the part cannot
  begin (`Language::joint`); otherwise the two are two items, and a stop written after a word that cannot end
  ("There is no. Water.") does not cut (REQ-JOIN-002, 007). A noun phrase left open at a part's end ("on the
  north" + "Wall is wet."; in Bangla a genitive and one word + a case-marked word) cannot be told from words: it is
  kept apart and marked unsure with its reason, joined only when word times show no pause (REQ-JOIN-008). Bangla, with no capitals, is decided by its words and
  the danda.
- The rule reads a grammar per language, not words in code: `LanguageDraft::grammar` (`GrammarDraft`: closed
  word classes by their Universal Dependencies tags, words that need a head, case endings, head direction and
  stop), shipped for `en`, `bn` and `es` and used when the field is left empty. A pause in the word times only adds
  doubt (`Join::Unsure`, shown "to confirm"), never a join (REQ-JOIN-004 to 006). A grammar the host sets is written
  behind its own bit of the `digits_are_decisive` byte, so settings without one encode as before.
- Two hearings that say one quantity in other words no longer raise a question: "twenty five" and "25", "twelve
  point five" and "12.5", "12mm" and "12 mm", "12 millimetres" and "12mm". A different quantity, number words that
  make no number, and a word heard as a number ("to" and "2") still ask (REQ-DOUBT-015).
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
