# The hub's protocol

A Shruti hub (`crates/shruti-server`) runs dictations for clients that attach with roles. Every transport carries
the same messages: gRPC uses `proto/shruti/v1/shruti.proto` (package `shruti.v1`); WebSocket, server-sent events and
plain HTTP use the JSON form on this page. The Rust values are `ClientMessage`, `Hello` and `ServerMessage` in
`crates/shruti-server/src/message.rs`; a transport is a thin adapter around a `Session`, and every transport runs the
contract suite `shruti_server::contract` (feature `contract`), so none behaves differently.

Not certified; no claim of compliance with any standard.

## Contents

1. [A session](#a-session)
2. [Roles and rights](#roles-and-rights)
3. [JSON conventions](#json-conventions)
4. [Client to hub](#client-to-hub)
5. [Hub to client](#hub-to-client)
6. [Resume, snapshot and expiry](#resume-snapshot-and-expiry)
7. [Slow clients and limits](#slow-clients-and-limits)
8. [Transports](#transports)

## A session

1. The client may first ask the hub to describe itself: its profiles (named settings a client may open, with their
   languages, sample rate, longest part and whether the client must keep its sound), `resumeSeconds`,
   `queueMessagesMax`, and hints where to cut sound into parts.
2. The client's first message is a hello: **open** a new dictation from a profile, or **attach** to one that exists,
   with a role and the number of the last event it has.
3. The hub answers with a **welcome** (the dictation's id, the role, the number of its last event), then the events
   the client does not have yet, or a refusal, which ends the session.
4. The client sends commands, each with an `ask` number it chooses. The sender gets one **answer** per command, with
   its `ask`; every session of the dictation gets the events, live words, notes and failures the command caused.
5. Either side ends the session. The hub's last message says why (**closed**).

A dictation's id is the only handle to it: it comes from the operating system's random source (128 bits) and must be
kept like a key. The hub also asks the host's authorisation hook for every hello and every message.

## Roles and rights

| Role | May send |
|---|---|
| `speaker` | everything: sound, cut, discard, pause, unpause, language, focus, undo, answer, edited, stop. One speaker at a time per dictation. |
| `editor` | the person's commands: language, focus, undo, answer, edited |
| `viewer` | nothing; only reads |

- A command outside the role is answered `notAllowed` and changes nothing; the session goes on.
- A second speaker is refused (`speakerPresent`), unless the host lets a new speaker take over; then the first one's
  session is closed as `replaced`, or, when it said it hands over, it hands over first (see
  [Handing over](#handing-over)).
- The host's hook decides who may have which role. With no hook nobody gets in. When the hook withdraws a right, the
  session is closed as `revoked` at its next message (or at once, when the host calls revoke).
- A command sent twice (a resend after a reconnect, two devices) counts once: the second answer is `alreadyHad`.

## JSON conventions

The conventions of `docs/javascript.md` hold: camelCase keys, a `kind` tag for enums with data, plain strings for
enums without, whole numbers, `null` for absent values on the way out, unknown keys refused on the way in. Events,
commands, answers, live words, notes, failures and the board have exactly the shapes of `docs/javascript.md`. Text is
private: never log it.

Two things differ from the JavaScript package, because the hub sends its own wishes and keeps sound off JSON:

- A client sends no `tick` and no `result`: the hub does that.
- Sound in JSON is `pcm16le`: the samples as little-endian signed 16-bit, in base64. WebSocket may carry sound as a
  binary message instead (see [Transports](#transports)).

## Client to hub

### Hello

```js
{ kind: "open", profile: "notes", role: "speaker" }
{ kind: "attach", dictationId: "…", role: "editor", receivedSeq: 17 }
```

`receivedSeq` is the last event the client has; 0 for none.

A speaker's hello may also say `takeOver: true` (take the speaker from a speaker who is there, when the hub's `takeover`
allows it), `lease` (the lease its welcome gave it: it resumes that speaker) and `handsOver: true` (when another speaker
takes over, this one hands over first; see [Handing over](#handing-over)). The client sends `handsOver` again with every
hello of that speaker. A hub older than this release refuses `handsOver` as an unknown key. gRPC: `Hello.hands_over`
(optional, off unless set), and `ServerEnvelope.handing_over` tells the speaker to hand over.

A service that opens sessions for people adds `onBehalfOf: "<person>"` to either hello (gRPC: `Hello.on_behalf_of`).
Only a caller allowed to delegate may send it; the hub checks that right again for every message, and a revoke by
either name ends the session.

Either hello may carry the dictation's W3C trace context, `traceparent: "00-<trace id>-<parent id>-<flags>"` (over
HTTP also the `traceparent` header of `POST /v1/sessions`; gRPC `Hello.traceparent`). One that does not fit the W3C
form is ignored, never refused. See [nadi.md](nadi.md).

### Commands

```js
{ kind: "command", ask: 5, command: { kind: "cut", part: 0, partStart: 0, length: 16000 } }
```

| `command.kind` | Other keys |
|---|---|
| `sound` | `part`, `partStart`, `offset`, `pcm16le` (base64) |
| `sound` (Sankshep) | `part`, `partStart`, `offset: 0`, `codec: "opus"`, `samples` (1 to 480000), `preSkip` (0 to 1280), `packets` (1 to 1600 base64 Opus packets of 1 to 1275 bytes, 20 ms, mono, 16 kHz): a whole part, compressed. Only to a hub whose welcome said `sankshep: true`; a hub without Sankshep answers a `problem` at `message.command.codec`. The hub decodes it in its sidecar and the engine gets the samples as an ordinary `sound`; a part it cannot decode is answered `refused` with `why: { kind: "conflict", rule: "sankshep not decoded" }`, and the client sends it again as PCM. JSON transports (WebSocket text, HTTP commands), not gRPC or binary. Off by default and gated: see [sankshep.md](sankshep.md) |
| `cut` | `part`, `partStart`, `length`, `voiced?` (default `true`: the client's speech detector heard a voice; with `false` the part is heard with no word list, or not at all under the profile's `hearUnvoiced = "skip"`, and a part too short for every recogniser, or answered with no text, ends as silence, a `notHeard` event with the reason `unvoiced` and its `start` and `length`, instead of "not understood"; words written for it anyway come as a phrase with `fromUnvoiced: true`; gRPC: `Cut.voiced`, unset is `true`) |
| `discard` | `part`, `partStart?`, `length?`, `why?`: the part's first sample on the dictation's clock, its samples (above 0, `partStart + length` within u64) and why the client dropped it, `silent` (judged silent under the cut policy `voicedRule: "share"`) or `short` (a tail too short to hold words). Each optional (a bare discard still works); a bad one is refused by name (`message.command.partStart`, `.length`, `.why`). The hub takes them off before the engine reads the command and adds them to the part's `discarded` event (`{ kind: "discarded", part, partStart, length, why }`) for every session and the committer; JSON transports (WebSocket, HTTP), not gRPC yet |
| (`cut`, `discard`) `segment?` | `{ after, why?, samples?, sampleRate? }`: the part is the first of a new capture segment, and why the one before ended. `after` is `deviceChange` (another input device or a new sample rate, `sampleRate` in Hz, 0 to 768000), `micLost` (the microphone went away; `why` such as `muted`, `ended`, `deviceLost`, `suspended`, `interrupted`) or `gap` (`samples`, above 0, never reached the capture; `why` `dropped` or `drift`). `why` is 1 to 32 ASCII letters. A client that loses samples in a gap leaves one part number unsent for them and starts the next part after them, so the engine reports that part `missing` with its range. The hub takes `segment` off before the engine reads the command and adds it to the part's phrase, `notHeard` or `discarded` event, for every session and the committer; a bad one is refused by name (`message.command.segment`, `.segment.after`, …). JSON transports (WebSocket, HTTP), not gRPC yet |
| `lostOnDevice` | `part`, `last`, `why` (`keyLost` or `evicted`), `bytes?`: parts the client lost on its device; answered by the hub itself and kept for the committer (`docs/host-api.md`), never passed to the engine; speaker only; WebSocket and HTTP |
| `stats` | `seq`, then any of `final`, `clickToFirstFrameMs`, `stopToDrainedMs`, `keptParts`, `keptBytes`, `quota`, `silentSamples`, `discarded`, `longTasks`, `longTaskMaxMs`, `captureCpuPermille`, `heapBytes`, `reconnects`, `resumedMs`, `catchUpPermille`: the device's measurements ([nadi.md](nadi.md)); answered by the hub itself (`taken`, `alreadyHad` for a `seq` already had), never passed to the engine; speaker only; WebSocket and HTTP |
| `pause`, `unpause` | |
| `language` | `code` |
| `focus` | `field?`, `row?`, `only?` |
| `undo` | `part?` |
| `answer` | `question`, `reply` |
| `edited` | `items` |
| `stop` | `nextPart` |

### Sync

```js
{ kind: "sync", ask: 9 }
```

Optional. The hub answers `{ kind: "synced", ask: 9 }` once every command sent before the sync has been taken and
every message queued for this session before it has been sent. A client uses it to know it is up to date, for
example before it shows "saved" or after a reconnect. gRPC: `ClientEnvelope.sync` and `ServerEnvelope.synced`.

## Hub to client

| `kind` | Other keys | Who gets it |
|---|---|---|
| `welcome` | `dictationId`, `role`, `latestSeq`; for a speaker also `lease` (given back in a later hello, it resumes this speaker), `nextPart` and `nextPartStart` (the part after every part the hub has seen, and the sample after all its sound: a speaker that took over numbers its parts from there); `sankshep: true` when the hub takes Sankshep parts ([sankshep.md](sankshep.md); absent otherwise) | the new session, first |
| `refusal` | `refusal`: `{ kind, limit?, retryAfterMs? }`, `kind` one of `notAllowed`, `unknownProfile`, `gone`, `speakerPresent`, `overLimit`, `noId`, `journalFailed`, `draining` (with `retryAfterMs`: the hub drains before a restart; try again after that long, at the same address) | a hello that was refused; the session ends |
| `event` | `event`: `{ seq, at, kind, … }` as in `docs/javascript.md` | every session, once each, in order of `seq` |
| `snapshot` | `board` (as `dictation.board()` in `docs/javascript.md`, with the cursor as `focus`), `latestSeq` | a session that cannot be sent its missing events one by one |
| `answer` | `ask`, `answer` (`taken`, `alreadyHad`, `ignored`, `refused`, `fault`) | the sender only |
| `notAllowed` | `ask` | the sender only |
| `live` | `live`: `{ part, settled, moving }` | every session; not numbered, not sent again |
| `speakers` | `speakers`: `{ part, speaker, turns, people }`, who spoke a part's words (see [Speakers](#speakers)); only from a hub with `[kantha]` | every session, after the part's phrase; not numbered, not journalled; a session that attaches gets the last of each part again, after its events. JSON transports, not gRPC yet |
| `note` | `note`: `cutByEngine` or `sendAgainFrom` | every session; after a rebuild, a speaker that attaches gets `sendAgainFrom` until it sends sound |
| `failure` | `failure`, as in a step's failures | every session |
| `readiness` | `readiness`: `{ ready, broken, questions, toConfirm, notPlaced, shownNotPlaced, instructions, notHeard, missing, beingHeard, awaited }`, as `dictation.readiness()` in `docs/javascript.md` | every session: when it begins (after its events or snapshot) and whenever it changes. It is the core's own answer to "may this be signed?": show it, never work it out in the client |
| `closed` | `reason`: `left`, `tooSlow`, `replaced`, `revoked`, `expired`, `journalFailed` or `draining` | the session, last |
| `handingOver` | `waitMs` | a speaker that said `handsOver`, when another takes over; and a replaced speaker that came back with its lease to send what the hub held for it, right after its catch-up. See [Handing over](#handing-over) |
| `goAway` | `retryAfterMs` | every session, last, when the hub drains before a restart or a deploy (in place of `closed`). Attach again to the same address after `retryAfterMs`, after the last event you have; it is not a failure, and kept sound stays kept. WebSocket closes with 1012 after it; gRPC `ServerEnvelope.go_away` |
| `synced` | `ask` | the session that sent the sync |
| `problem` | `path`, `problem` | a client whose message did not fit the protocol; the session ends (WebSocket closes with 1007, gRPC ends with `INVALID_ARGUMENT`, HTTP answers 400) |

Within one session messages come in order: the answer to a command before the events it caused, and events in the
order of their numbers.

## Speakers

A hub whose config has `[kantha]` (`docs/server.md`; the cargo feature `kantha`) works out who spoke each part's words,
with Kantha, at its edge, never in the engine:

```js
{ kind: "speakers", speakers: { part: 4,
    speaker: 2,                                       // the speaker of most of the part, or null
    turns: [ { fromWord: 0, toWord: 6, speaker: 2, confidence: 912 },
             { fromWord: 7, toWord: 11, speaker: 1, confidence: null } ],
    people: [ { speaker: 1, role: "interviewer", enrolled: null },
              { speaker: 2, role: null, enrolled: null } ] } }
```

- `speaker` is a number for the dictation, from 1, never reused and never changed. Map it to a person through `role`
  (the `label` of your cuts) or `enrolled`, never through the hub.
- `turns` are runs of the phrase's words (parted by spaces), both ends included; a word in no run takes `speaker`. A
  phrase with no word times gets `speaker` only. `confidence` is in thousandths, `null` when the evidence gave none.
- `people` is every speaker of the dictation known so far, by number.
- The evidence, in precedence: a cut's `label` (the host's button) over a recognised enrolled voice, over the
  recogniser's own speaker turns (a recogniser set to `diarize`, `docs/recognisers.md`), over the Kantha sidecar's
  clustering (`[kantha] command`). An anonymous label that falls mostly under a `label` becomes that speaker. A
  recogniser's labels hold within one part; the sidecar's hold for the whole dictation.
- A part's phrase never waits for its speakers: they come after it, as soon as they are known, or not at all (a part
  nothing speaks for, a full queue). A sidecar that is missing, busy or failing gives nothing at once; the hub waits
  for its answer at most `[kantha] budget_ms` (and never holds a phrase for it).
- It is not an event: not numbered, not journalled, not in the committer's pull. The hub keeps the last of each part
  (at most 4096 parts) and sends them to a session that attaches after its events; after a hub restart they are gone,
  as the digests of parts heard before it are. Speaker numbers start again after a restart.
- Enrolled voices are not handed to the hub yet: `enrolled` stays `null`.

## Handing over

A speaker that says `handsOver: true` in its hello hands the speaker over without losing sound when a hello that asks
to take over (`takeOver`) comes from another device:

1. The hub sends it `{ kind: "handingOver", waitMs: 1500 }` and keeps the new speaker's welcome back. Meanwhile any
   other speaker is refused as `speakerPresent`.
2. The old speaker stops taking sound, sends what it has not sent (its look-back and anything kept: the open part is
   cut where its sound ends), waits for the answers, attaches again as an editor if it likes, and leaves its speaker
   session. Leaving is its answer.
3. Then the new speaker gets its welcome: its `nextPart` and `nextPartStart` come after everything the old one sent,
   so the two never share a part number or a sample.

When the old speaker has not left after `waitMs` (it is offline, frozen or gone), the hub falls back: it **holds** the
old speaker's open part (the part it sent sound of and no cut), up to three parts after it and the sound it may still
have (the time since its last sound came, at most 10 s, and a second more), for the hub's resume time; the new
speaker's welcome comes after the held range; the old session is closed as `replaced`. While a part is held it is
neither cut at what arrived nor reported missing, and later parts wait for it, as parts wait for every part before
them (`readiness.awaited` shows it). Then:

- The replaced speaker comes back with its lease (a reconnect of the same client): it is attached as the speaker of
  what is held, its catch-up ends with `handingOver`, and it may send only the sound, cuts and discards of held parts,
  within the held sound, under their own numbers; anything else is answered `notAllowed`. When it leaves, the held
  parts it sent nothing for are discarded, and an open part it did not finish is cut at what arrived.
- It never comes back: when the hold ends, the open part is cut at what arrived (`cutByEngine`) and the held parts that
  never came are `missing` (in `readiness.missing` too), with the samples where they would have been.

The hold is kept beside the dictation's journal, never in it (the file journal's `<id>.journal.hold`, replaced
atomically, removed when the hold ends), so the journal reads as before on any hub. A new hub after a crash or a restart holds the same parts again, from the
first part not committed, until the same moment on its clock, and the replaced speaker comes back to it with its lease
as if the hub had never stopped. The new hub has none of the sound that came before the crash (no journal holds
sound): the replaced speaker sends it again with the rest, and if it never comes back, a held part whose sound came
only before the crash is missing with the others when the hold ends. A speaker that did not say `handsOver` (an older client) is replaced at once, as before. The hub's own command
for the hold is `Command::Reserve` in shruti-core (written as `{ kind: "reserve", first, last, end, waitMs }` in logs;
a client never sends it).

## Resume, snapshot and expiry

- The hub writes each step's events to its journal before any client sees them. A host chooses the journal: in memory
  (the default; a crash loses the dictation) or files on its own disk, synced on every step.
- A client that lost its connection attaches again with the last event it has and gets exactly the events after it.
- When those are more than the hub sends one by one (`resume_events_max`), or the client claims an event the hub
  never had (the hub crashed after the client saw it), the hub sends a `snapshot`: the board as it stands and the
  number of its last event. The client replaces what it shows; events after `latestSeq` follow as usual. There is
  never a silent gap.
- A dictation with no session for `resumeSeconds` is ended and its journal deleted. A later attach is refused as
  `gone`: start a new dictation.
- Before a restart the hub drains (`docs/server.md`): new hellos are refused as `draining`, every session ends with
  `goAway`, hearings under way end and are journalled. The client comes back after `retryAfterMs`, as after a dropped
  connection but without counting a failure.
- After a crash the hub rebuilds every dictation whose journal has not expired. A speaker that attaches gets
  `{ kind: "note", note: { kind: "sendAgainFrom", part, offset } }` and sends the sound again from there, with the same
  part numbers. A client that keeps no sound gets the missing range reported as events.

## Slow clients and limits

- Every session has a queue of at most `queueMessagesMax` messages. The dictation never waits for a client: when the
  queue is full, that session is closed as `tooSlow` after the messages it holds. The client attaches again from the
  last event it has. Other sessions and the dictation go on.
- The hub holds totals over all dictations: dictations at once, sound room (each dictation reserves its own
  `keptSoundMsMax`), sessions per dictation. Past one, the hello is refused as `overLimit` with the limit's name.

## Transports

`docs/server.md` gives the exact endpoints, with examples; these are the mappings every transport keeps.

| Transport | Session | Client messages | Hub messages |
|---|---|---|---|
| gRPC (HTTP/2) | one `Hub.Session` stream | `ClientEnvelope`: `hello` first, then `command` | `ServerEnvelope` |
| WebSocket | one socket | JSON text messages; sound may be a binary message | JSON text messages |
| Server-sent events with HTTP | a session id given by the hello call | the hello and each command as an HTTP `POST` with a JSON body; the response holds the `welcome`, `refusal`, `answer` or `notAllowed` | `text/event-stream`, one JSON message per event; an `event` message carries its `seq` and a `snapshot` its `latestSeq` as the SSE `id`, so `Last-Event-ID` resumes. One stream per session: a second replaces the first, which ends |
| HTTP/1.1 or HTTP/2, no stream | as above | as above | long polling: a `GET` returns the messages queued so far, waiting a short time when there are none. (`GET …/events?after=<seq>&wait=<s>`, `docs/server.md`) |

Over HTTP a resume (`Last-Event-ID`, or a poll whose `after` is not the last event handed out) attaches the session
again. When the hub refuses that attach, the HTTP session is deleted and the response carries the refusal with its
status (403 `notAllowed`, 404 `gone`, 409 `speakerPresent`, 503 `overLimit` …); every later request on that session
id gets 404. A client then opens a fresh session with an attach hello after the last event it has, with a growing
pause, and counts the connection as up only once a welcome arrives.

A binary sound message on WebSocket is, all numbers little-endian: `ask` (8 bytes), `part` (4 bytes), `partStart`
(8 bytes), `offset` (8 bytes), then the samples as signed 16-bit. It means the same as a `sound` command.

The caller's identity comes from the transport's own authentication (a bearer token, a client certificate) and is
given to the hub as a `Caller`; it is never part of these messages.
