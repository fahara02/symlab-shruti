# Host API: hooks, admin and committer (1.1)

A host runs `shruti-server` beside its own server. The hub asks the host who a caller is and what they may do, over
HTTP. The host opens and ends dictations, grants and revokes rights, and stores the committed text, through an admin
listener that only the host can reach.

Names in these messages are the host's own ids. The hub never logs them, and never logs tokens or text.

## Configuration

```toml
[authorise]
mode = "http"
identify_url = "http://127.0.0.1:3000/hooks/identify"
authorise_url = "http://127.0.0.1:3000/hooks/authorise"
hook_token_env = "SHRUTI_HOOK_TOKEN"   # sent to both hooks as `Authorization: Bearer …`
cache_seconds = 30                     # authorise answers kept this long (0 to 300)
timeout_ms = 2000                      # a hook slower than this counts as "no"

[admin]
listen = "127.0.0.1:7710"              # its own listener, never the public one
allowed_from = ["127.0.0.1"]           # peers that may connect; any other is refused before reading
token_env = "SHRUTI_ADMIN_TOKEN"       # every admin request carries `Authorization: Bearer …`
commit_hold_seconds = 3600             # a dictation whose commits are not all acked is kept this long past its expiry
```

## Hooks (the hub calls the host)

### Identify

The hub calls this once per connection, before the WebSocket upgrade or HTTP session, with the credential the client
presented: the `bearer.<token>` WebSocket protocol, or `Authorization: Bearer`. Use a single-use, short-lived ticket
here, not a session token.

```
POST identify_url
{ "token": "…", "peer": "203.0.113.7:51544" }

200 { "principal": "user-17", "onBehalfOf": "person-4711", "tenant": "tenant-3" }   # onBehalfOf, tenant optional
401 or 403                                                                            # unknown caller: refused, no socket
```

A timeout, a 5xx or a body that does not fit counts as an unknown caller.

### Authorise

The hub calls this for every open, attach and message. Answers are cached per `(principal, onBehalfOf, tenant, ask)`
for `cache_seconds`, so the frames of a session never wait on the host. A grant pushed through the admin API answers
first, without a call.

```
POST authorise_url
{ "principal": "user-17", "onBehalfOf": "person-4711", "tenant": "tenant-3",
  "ask": { "kind": "open", "profile": "notes", "role": "speaker" } }
  # or { "kind": "attach", "dictationId": "…", "role": "editor" }
  # or { "kind": "message", "dictationId": "…", "role": "speaker" }

200 { "allow": true }
200 { "allow": false, "reason": "consentWithdrawn" }    # reason: up to 64 letters, digits, - or _
```

When an answer turns from allow to deny, the session is closed at its next message as
`{ "kind": "closed", "reason": "revoked", "detail": "<reason>" }`.

### Vocabulary (optional)

With `vocabulary_url` set in `[authorise]`, the hub asks the host for a dictation's key terms (names, products, places)
and adds them to every recogniser's word list for that dictation. Answers are kept for `cache_seconds` (at least 5 s).

```
POST vocabulary_url
{ "dictationId": "…" }

200 { "words": ["turbine-7", "Motijheel"] }      # at most 200, each 1 to 64 characters
```

A failure or any other status gives no extra words; hearing never waits beyond `timeout_ms`. A part the client heard
no voice in (a cut with `voiced: false`) is heard with no word list at all, neither the profile's nor these key terms
(see [Silence](#silence-parts-without-a-voice)).

## Admin (the host calls the hub)

Every request carries `Authorization: Bearer <admin token>` and comes from an `allowed_from` address. Bodies are JSON;
errors are `{ "problem": "…", "path": "…" }` with 400, 401, 403, 404 or 409, and 503 while the server drains.

### Dictations

```
POST /v1/admin/dictations
{ "profile": "notes", "onBehalfOf": "person-4711", "tenant": "tenant-3", "label": "note-889" }   # label optional, ≤ 128 chars
201 { "dictationId": "…" }
```

The host opens the dictation without holding a session. A client then attaches to it, as speaker, with its own ticket.
A dictation that nobody attaches to expires after `resumeSeconds`, as any other.

```
GET /v1/admin/dictations?onBehalfOf=person-4711&tenant=tenant-3      # both filters optional
200 { "dictations": [ { "dictationId": "…", "profile": "notes", "onBehalfOf": "person-4711", "tenant": "tenant-3",
                         "label": "note-889", "sessions": 2, "speaker": true, "latestSeq": 41, "ackedSeq": 38,
                         "expiresAtMs": null } ] }

POST /v1/admin/dictations/{id}/end
{ "reason": "sessionClosed" }                                          # optional
204
```

`end` stops the dictation: its sessions are closed as `revoked` with the reason. Its commits stay readable until they
are acked or the hold runs out.

### Grants

A grant lets a person have roles on one dictation until a moment, without asking the authorise hook.

```
POST /v1/admin/grants
{ "dictationId": "…", "person": "person-4711", "roles": ["speaker", "editor"], "untilMs": 1798400000000 }   # untilMs optional
204

DELETE /v1/admin/grants
{ "dictationId": "…", "person": "person-4711", "reason": "consentWithdrawn" }
204
```

A deleted grant closes that person's sessions on the dictation at once, as `revoked` with the reason. It also drops
the cached authorise answers for that person and dictation.

### Drain

```
POST /v1/admin/drain
{ "graceMs": 15000 }                                                 # optional; default [server] drain_grace_seconds
202 { "draining": true, "graceMs": 15000 }
```

The same as SIGTERM: the server drains before it stops (`docs/server.md`, "Draining before a restart"). `/readyz`
answers 503 at once; every session ends with `goAway`; a new session or dictation is refused as `draining`, and so is
`POST /v1/admin/dictations`: `503 { "problem": "draining", "path": "", "retryAfterMs": 1000 }` with `Retry-After`.
Hearings under way end and are journalled, then the process exits with 0. Draining again changes nothing.

## Restarts: `goAway` and `draining`

A hub that drains before a restart or a deploy tells every session so, and refuses new ones meanwhile:

- `{ "kind": "goAway", "retryAfterMs": 1000 }`: the session's last message, before its socket closes (WebSocket close
  code 1012), its event stream ends, or in the answer to its next poll. Attach again to the same URL after
  `retryAfterMs`, after the last event you have.
- `{ "kind": "refusal", "refusal": { "kind": "draining", "retryAfterMs": 1000 } }` (HTTP 503 with `Retry-After`): a
  hello while the hub drains. Try again after `retryAfterMs`.

Neither is a failure: `@fhr-den/symlab-shruti-client` and shruti-browser wait `retryAfterMs`, do not grow their pause
between failed attempts for it (`session.failures` stays as it was), keep the device journal, and send its unconfirmed
parts again once the restarted hub says where from (`sendAgainFrom`). A client that does not know `goAway` sees the
close and reconnects as it always did. The committer's hold and forwarded sound waiting in the spool stay on disk for
the next start, which rebuilds every dictation from its journal before it listens.

A restart keeps the host's view of every dictation it rebuilds: what it was opened with (profile, `onBehalfOf`,
`tenant`, `label`), the grants given or taken back since, the trace its sessions came with, and the host's last ack.
They are kept beside the dictation's journal (`<id>.journal.meta`, `<id>.journal.acks`), so after the restart the
commits and the list show every field as before, and the pull goes on after the last ack: what was not acked comes
again, what was acked never does.

## Committer (the host stores what was said)

The host pulls committed events, stores them, and acks them. Until an event is acked, its dictation's journal is kept,
past its expiry if need be, but for no more than `commit_hold_seconds`. After that the dictation goes, and the next
pull reports it once as `{ "kind": "lost", "dictationId", "fromSeq", "toSeq", "phrases", "words", "sound" }`: the events
that were never acked, how many phrases and words they held, and how many parts' sound was never forwarded.

```
GET /v1/admin/commits?tenant=tenant-3&max=200&waitMs=20000          # tenant optional; waits up to waitMs for news
200 { "commits": [
  { "dictationId": "…", "tenant": "tenant-3", "onBehalfOf": "person-4711", "seq": 39,
    "event": { "seq": 39, "at": 1798…, "kind": "phrase", "phrase": { "part": 4, "start": …, "length": …, "text": "…",
               "language": "en", "recogniser": "…", "confidence": 912, "doubt": {…}, "gaps": [], "times": [],
               "soundSha256": "9f2c…", "saidAtMs": 1798…,
               "rehomedFrom": { "dictationId": "…", "part": 6 } } } },
  { "dictationId": "…", "tenant": "tenant-3", "onBehalfOf": "person-4711", "seq": 40,
    "event": { "seq": 40, "kind": "placed", "placement": { "revision": 7, "changes": [ … ] } } }
] }

POST /v1/admin/commits/ack
{ "acks": [ { "dictationId": "…", "seq": 40 } ] }
204
```

- Events are exactly those of `docs/javascript.md`, with `seq` from 1 per dictation and no holes. A host stores them
  idempotently by `(dictationId, seq)`; phrases are identified by `(dictationId, part)`, and words by their index in
  the phrase.
- A pull returns only events after each dictation's acked seq, oldest first, at most `max`. It never drops one: a
  host that does not ack gets the same events again. This is the back-pressure, and the hold above bounds it.
- `ack` is idempotent; an ack below the current one changes nothing.
- A phrase event already carries its `language` and `confidence` (permille), as in `docs/javascript.md`.
- A phrase event in a pull carries the same marks as in a session: `label`, `saidAtMs`, `rehomedFrom` and
  `soundSha256`, each when known (see [A phrase's sound identity](#a-phrases-sound-identity)).
- A `discarded` event in a pull carries the part's range and why as in a session: `partStart`, `length` and `why`,
  when the client said them (see [Every sample accounted for](#every-sample-accounted-for)).
- A phrase, `notHeard` or `discarded` event of the first part of a capture segment carries its `segment` as in a
  session (see [Capture segments](#capture-segments-a-device-change-a-microphone-lost-a-gap)).
- Silence is a `notHeard` event with the reason `unvoiced` and the part's `start` and `length`, never a phrase; a
  phrase written for a part the client heard no voice in carries `fromUnvoiced: true` (see
  [Silence](#silence-parts-without-a-voice)). Both are the same in a session and in a pull.

## Sound to the host (opt-in per profile)

The hub keeps no recording. A host that must keep each part's sound, with the person's consent, asks for it per
profile:

```toml
[profiles.notes]
forward_sound = { url = "http://127.0.0.1:3000/hooks/sound", timeout_ms = 5000, token_env = "SHRUTI_HOOK_TOKEN" }

[admin]
sound_spool = "/var/lib/shruti/sound"   # on its own volume, out of backups; required for forward_sound
sound_spool_bytes_max = 2000000000
```

Each heard part is written to the spool (a WAV, then renamed into place) before it is posted, so a hub restart loses
none. A part that does not fit in the spool is reported as `soundNotForwarded` with `why: "spoolFull"`.

Once a part is heard (its phrase, or its `notHeard`, is committed), the hub posts the part's sound before releasing it:

```
POST url
Content-Type: audio/wav                       # PCM16 mono at the profile's rate
Shruti-Dictation: …
Shruti-Part: 4
Shruti-Part-Start: 412800                     # samples from the dictation's start
Shruti-Sha256: <hex of the WAV body>         # SHA-256 of the whole body, header included
Shruti-Sound-Sha256: <hex of the samples>     # SHA-256 of the samples alone: the phrase's soundSha256
Shruti-Tenant: tenant-3                       # when the dictation's caller named one
Shruti-OnBehalfOf: person-4711
Authorization: Bearer <token_env>

2xx: taken
```

The post never holds the dictation up, and the sound is kept until the host has it:

- On a failure or a timeout the hub posts again with a growing, jittered pause (from 1 s, at most 60 s), for as long as
  `commit_hold_seconds` allows. The host dedupes by `Shruti-Sha256` and `Shruti-Part`, so a post sent again is safe.
- The sound is released only on a 2xx, on `410 Gone` (the host does not want it, for example after consent was
  withdrawn), or when the hold ends. A hold that ends is reported once as the failure
  `{ "kind": "soundNotForwarded", "part", "why": "holdExpired" }` to every session and to the committer, and counted
  in the dictation's `lost` (`sound` parts).
- Sound waiting to be forwarded counts against the dictation's own sound room (`keptSoundMsMax`). When it is full, new
  sound is refused typed (`overLimit`, limit `kept_sound_ms_max`), never dropped silently.

A part that came as Sankshep (the optional compressed path, off by default; [sankshep.md](sankshep.md)) is posted as
the Ogg file of the packets the client sent, never encoded again: `Content-Type: audio/ogg; codecs=opus`,
`Shruti-Sha256` over the Ogg body, `Shruti-Sound-Sha256` over the samples the hub's pinned decoder made of it, and
`Shruti-Compressed-Sha256`, the phrase's `compressedSha256`: the SHA-256 of each packet's length (u16, little-endian)
and bytes, in order. The phrase of such a part carries `compressedSha256` beside `soundSha256`.

## A part's label and when it was said

A client may put two things on a `cut`: `label` (up to 32 letters, digits, `-` or `_`; the host defines what it means,
who spoke, say) and `saidAtMs` (the wall time of the part's first sample, as the client measured it). The hub keeps
them and adds them to that part's phrase event, for every session and in the committer's pull. shruti-browser sends
`saidAtMs` on every cut, and `label()` cuts the open part and labels the parts after it. A cut may also say
`rehomedFrom` (next section).

## A phrase's sound identity

Every phrase event of a part the hub heard carries two more fields, for every session and in the committer's pull,
so a host can keep each phrase exactly once when a part reaches it through more than one dictation:

- `soundSha256`: the SHA-256, in lowercase hexadecimal (64 characters), of the part's samples exactly as the hub heard
  them: each sample a 16-bit signed integer written as two bytes, little-endian, in order, mono, with nothing before
  or after (no WAV header, no rate). The same samples give the same digest in any dictation. A host that has the
  part's forwarded sound recomputes it from the WAV body after its 44-byte header, and the post also says it as
  `Shruti-Sound-Sha256`; `Shruti-Sha256` stays the digest of the whole WAV body, as before.
- `rehomedFrom: { "dictationId", "part" }`: the part was moved by a re-home, and this is where it was first cut. A
  client that re-homes (shruti-browser, when its dictation ended during an outage) sends its held parts to the host's
  new dictation, numbered from part 0, and says on each moved part's `cut` where that part came from. After two
  re-homes it still names the first dictation, so every copy of a part names the same place.

A part the old dictation had heard, whose phrase was lost when it ended, is heard again in the new one. A host that
stores phrases by `rehomedFrom` when there is one, and by `(dictationId, part)` when there is none, stores it once;
when the stored phrase is there under the origin with the same `soundSha256`, the new phrase is the same sound heard
again. `rehomedFrom` alone does not say the old dictation heard the part (the cut may never have reached it), only
where it began. On a `cut`, `rehomedFrom` must be an object of exactly those two keys, with a dictation id (1 to 64
letters, digits, `-` or `_`) and a part number (0 to 4294967295); anything else is refused by name
(`message.command.rehomedFrom`, `.dictationId` or `.part`), as a bad `label` is.

The hub keeps these marks in memory, bounded. After a hub restart a part heard before it is not heard again, so its
phrase, sent again from the journal, has no `soundSha256`; a client that sends its cuts again brings its own marks
back.

Failures of forwarded sound reach the committer as `{ "kind": "soundNotForwarded", "dictationId", "part", "why" }`, `why`
one of `holdExpired`, `spoolFull`, `spoolFailed`.

## Every sample accounted for

A client may drop a part on its device instead of sending it to be heard. shruti-browser does so for a tail too short to
hold words (`why: "short"`) and, under the cut policy `voicedRule: "share"`, for a part its cutter judged silent
(`why: "silent"`). It then sends a `discard` with the part's range:

```
{ "kind": "command", "ask": 9, "command": { "kind": "discard", "part": 5, "partStart": 72000, "length": 24000, "why": "silent" } }
```

`partStart` is the part's first sample on the dictation's clock, `length` its samples (above 0); both whole numbers,
with `partStart + length` within u64, and `why` is `silent` or `short`. Each is optional, so an older client's bare
`{ "kind": "discard", "part": 5 }` still works, and its event says none of them. A bad one is refused with 400 naming
it (`message.command.partStart`, `.length` or `.why`), as a bad mark on a cut is. The hub keeps them as the part's
marks (in memory, bounded) and adds them to the part's `discarded` event, for every session and in the committer's
pull:

```
{ "seq": 17, "at": 1798…, "kind": "discarded", "part": 5, "partStart": 72000, "length": 24000, "why": "silent" }
```

A discarded part is a part like any other: it keeps its number, so a host sees a continuous part sequence. Every part
of a dictation ends as exactly one of a phrase (`phrase.start`, `phrase.length`), a `notHeard` (`notHeard.start`,
`notHeard.length`), a `discarded` part (`partStart`, `length`, `why`) or a run of `missing` parts (`missing.from`,
`missing.to`). So, for each dictation:

> samples of phrases + samples of notHeard + discarded ranges (+ missing) = all samples the client captured

and the parts' ranges, in part order, follow one another with no gap and no overlap. A discarded range keeps the
timeline right: the offset of every later part is still the time since the dictation began, and a host that lines
phrases up with the sound (or with `saidAtMs`) needs no correction for what was dropped. shruti-browser sends the range
and why on every discard it makes, keeps them in the discard's journal row, and sends them the same when it sends the
discard again after a reconnect or a reload.

## Capture segments: a device change, a microphone lost, a gap

A capture may say that the microphone changed under it (Ison 1.4's marks): another input device or a new sample rate,
the microphone lost (muted, unplugged, the system took the audio), or samples that never reached the capture (render
quanta dropped, the audio clock drifting). shruti-browser then cuts the open part at that exact sample, so no part
holds sound from both sides, and says on the first part after it (its `cut`, or its `discard`) why the segment before
ended:

```
{ "kind": "command", "ask": 12, "command": { "kind": "cut", "part": 7, "partStart": 131034, "length": 71040,
  "segment": { "after": "gap", "why": "dropped", "samples": 43 } } }
```

`after` is `deviceChange` (with `sampleRate`, in Hz, 0 when the browser did not say), `micLost` (with its `why`) or
`gap` (with `samples` and `why`, `dropped` or `drift`). The hub adds `segment` to that part's phrase, `notHeard` or
`discarded` event, for every session and in the committer's pull. How each one is accounted for:

- **A device change or a microphone lost** loses nothing the capture had: the next part starts at the next sample on
  the dictation's clock. The clock counts captured samples, so the time the microphone was away is not on it; the
  `segment` is what says the sound on either side was not continuous.
- **A gap** lost samples. shruti-browser leaves one part number for them and never sends it, and starts the next part
  after them. The engine reports that part `missing`, with `from` and `to` around the lost samples (`from` is where the
  last phrase or `notHeard` before it ended, so a discarded part just before the gap is inside the range too). It
  counts in the samples-lost budget (P6, `shruti_samples_missing_total`, with an alert) and shows in readiness as a
  missing part. Nothing is padded with silence, and nothing is joined across the hole.

A bad `segment` is refused by name (`message.command.segment`, `.segment.after`, `.segment.why`, `.segment.samples` or
`.segment.sampleRate`). Hubs older than this release refuse any `segment`: shruti-browser's `segmentMarks: false`
sends none; its parts are still cut at the marks, and a gap is still a missing part.

## Silence: parts without a voice

A client's cut says whether its speech detector heard a voice in the part (`voiced`, true when left out). For a part
cut with `voiced: false`:

- **Heard with no word list.** The part is sent to its recogniser with an empty word list (the profile's words and the
  host's key terms both left off): a word list on near-silence is how a recogniser comes to "hear" its terms there.
  Quiet speech the client did hear a voice in still gets the list.
- **`hearUnvoiced`.** A profile's settings may say `hearUnvoiced = "ask"` (the default) or `"skip"`. With `"ask"` the
  part is heard as above: soft or whispered speech can fall under a client's voice rule, and skipping it would lose
  the words. With `"skip"` no recogniser is asked: nothing is paid for, and the part ends as silence at once. Any other
  value is a problem of the config (`profiles.<name>.settings.hearUnvoiced`).
- **Silence ends with no phrase.** When no words come (an empty answer, a skipped part, or a part too short for every
  recogniser), the part ends as `notHeard` with the reason `unvoiced` and its range:

  ```
  { "seq": 21, "at": 1798…, "kind": "notHeard",
    "notHeard": { "part": 6, "start": 96000, "length": 32000, "reason": "unvoiced", "gaps": [] } }
  ```

  It is not "something said that nobody understood": it is not in `readiness.notHeard`, keeps nothing from being
  ready, and needs no look. It is the part's one ending, so the sample accounting above stays exact, and the client
  lets the part's rows go on it as on every `notHeard`.
- **Words anyway.** When a recogniser writes words for such a part (the client's detector missed a voice, or the
  recogniser made them up), they are kept as a phrase, marked `fromUnvoiced: true` (left out otherwise), so a host can
  show them as doubtful. gRPC: `Phrase.from_unvoiced` and `NOT_HEARD_REASON_UNVOICED`.

Before this, an empty answer for a part without a voice was committed as a phrase with empty text, and its word list
was sent with it. A host that read empty phrases as silence now sees `notHeard` with the reason `unvoiced` instead.
Journals written before still read; a reader older than this one refuses a journal holding the new ending or the
marked phrase by its tag rather than misread it.

## Parts lost on a device

A browser keeps each part's sound sealed on the device until the hub has it (see
[The browser client's device journal](#the-browser-clients-device-journal-sanchay)). When it can no longer open what it
kept (its key was lost with the site's data, say), it tells the hub through the dictation's speaker session, once per
run of parts:

```
{ "kind": "command", "ask": 7, "command": { "kind": "lostOnDevice", "part": 3, "last": 5, "why": "keyLost", "bytes": 48200 } }
```

The hub answers it itself (`taken`; `notAllowed` for a session that is not the speaker), over WebSocket and HTTP
(not gRPC yet); the engine never sees it. Those parts never arrive, so the core reports them `missing`, as any part that
never came, once a later part or the stop is known. The committer's next pull gives the report once:

```
{ "kind": "lostOnDevice", "dictationId": "…", "tenant": "tenant-3", "onBehalfOf": "person-4711",
  "part": 3, "last": 5, "why": "keyLost", "bytes": 48200 }
```

`why` is `keyLost` (no key opens the kept sound) or `evicted` (the browser removed it); `bytes` is what the client
counted. A report that is not of that form is refused by name (`message.command.part`, `.last`, `.why`, `.bytes`, or
an unknown key); one report names at most 100000 parts. The hub keeps at most 10000 reports not yet pulled; past it the
oldest go.

## Telemetry in the pull (Nadi)

Each commit of a dictation whose browser sent a `traceparent` carries the hub's span of that trace as `traceparent`;
pass it on to the archive call. The pull also gives, each once:

- `{ "kind": "deviceStats", "dictationId", "tenant", "onBehalfOf", "traceparent", "stats": { … } }`: a speaker's
  report of what its device measured (`stats` command);
- `{ "kind": "alert", "budget", "value", "limit", "dictationId", "part", "site" }`: a budget that must hold broke
  (P6 samples lost, P7 duplicates that got through, P13 restart slower than 5 s); only in a pull without `tenant`.

The committer reports its duplicates since its last report with `POST /v1/admin/duplicates`
`{ "refused": 2, "passed": 0 }` (204); a duplicate that passed raises a P7 alert. See [nadi.md](nadi.md).

## The browser client's device journal (Sanchay)

`@fhr-den/symlab-shruti-browser` keeps each recording's sound on the device until the hub confirms it heard each part.
Its journal, Sanchay, is importable on its own as `@fhr-den/symlab-shruti-browser/sanchay`.

**Keys.** Each recording (dictation) has its own AES-GCM key; every sound row is sealed under it with a fresh random
96-bit nonce, and the seal binds the row's format, person, dictation, part, offset, kind and key id. A recording key is
stored only wrapped (AES-GCM key wrap) by the person's wrapping key on this device: a non-extractable `CryptoKey`
(wrap and unwrap only) made at first use and kept in IndexedDB beside the rows, bound to the person id the app gives
as `journal.owner`. Another person signed in on the same device gets another wrapping key and never sees the first
person's rows. Nothing about the keys leaves the device or reaches the hub.

| IndexedDB store | Holds |
|---|---|
| `rows` | rows by key: `sound` (format 2: `v`, `keyId`, `iv`, `sealed`), `cut`, `discard`, `lost` (a report for the hub) |
| `keys` | recording keys: `{ key, owner, dictationId, wrapId, iv, wrapped }` |
| `wraps` | wrapping keys: `{ key, owner, cryptoKey (non-extractable), createdAtMs, retiredAtMs? }` |
| `meta` | the database's own id, to tell a database that is new |

A second database (`<name>-marker`) names the dictations with rows on the device, so rows the browser evicted are told
at the next start.

- `rotateKey()`: new recordings use a new wrapping key; rows sealed before stay readable until they are sent, then go
  with their recording key, and the old wrapping key goes once no recording key uses it. Nothing is sealed again.
- `signOut()`: the person's keys are deleted only when every row of theirs is confirmed sent; otherwise it is refused
  with `unsentKept` and `{ dictations, parts, bytes }`. `signOut({ discard: true })` deletes their rows (reported as
  `discarded`) and then their keys.
- A lost key (site data partly cleared, a profile reset, an unwrap that fails): the rows can no longer be opened. The
  app is told `keyLost { dictationId, parts, bytes }` once, the hub is told `lostOnDevice` (above), and only then do the
  unreadable rows go. Rows written before Sanchay (sealed under the host's `journal.key`) are read with that key when
  the app still gives it, sent and deleted, never sealed again; without it they are reported as `keyLost`.

**Room.** At first use the page asks `navigator.storage.persist()`. The worker asks `navigator.storage.estimate()`
every `quota.everyMs` (default 30 s) and before each new recording, and counts what the journal writes and frees in
between. Two caps: the soft cap (the lower of `quota.softRatio`, default 0.7, of the quota and `quota.softBytes`) and the
hard cap (`quota.hardBytes`, default 0.9 of the quota).

| State (`onJournal`) | When | What happens |
|---|---|---|
| `quotaLow` | the soft cap is reached | a warning; a new recording is refused with `quotaFull`; one under way goes on |
| `quotaFull` | the hard cap is reached | every capture pauses at its exact sample (tab state `quotaFull`), nothing dropped |
| `quotaOk` | back under the soft cap | (`quotaLow` with `was: "quotaFull"` when only under the hard cap) the speaking tab hears `onResumeWanted` |
| `evicted` | at start, rows the marker names are gone | `{ whole, dictations: [{ dictationId, sinceMs }] }`, told once |
| `ephemeralStorage` | persistence refused and a quota under 300 MB | a warning (a private window, say); everything still works |
| `keyLost` | rows no key opens | `{ dictationId, parts, bytes }`, told once |

Rows the hub has not confirmed are never evicted to make room for the quota. The host's own `journal.bytesMax` and
`journal.ageMaxMs` still bound the journal as before, each drop reported (`room`, `age`).

## Coming next

- Enrolled voices for speakers: a host handing its voiceprints in when a dictation opens, so `speakers.people` can
  name `enrolled` ids (speakers themselves are in this release: `docs/protocol.md`, "Speakers").
- After a hub restart, a rebuilt dictation's list entry has no profile, tenant or label yet.
