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

A failure or any other status gives no extra words; hearing never waits beyond `timeout_ms`.

## Admin (the host calls the hub)

Every request carries `Authorization: Bearer <admin token>` and comes from an `allowed_from` address. Bodies are JSON;
errors are `{ "problem": "…", "path": "…" }` with 400, 401, 403, 404 or 409.

### Dictations

```
POST /v1/admin/dictations
{ "profile": "notes", "onBehalfOf": "person-4711", "tenant": "tenant-3", "label": "visit-889" }   # label optional, ≤ 128 chars
201 { "dictationId": "…" }
```

The host opens the dictation without holding a session. A client then attaches to it, as speaker, with its own ticket.
A dictation that nobody attaches to expires after `resumeSeconds`, as any other.

```
GET /v1/admin/dictations?onBehalfOf=person-4711&tenant=tenant-3      # both filters optional
200 { "dictations": [ { "dictationId": "…", "profile": "notes", "onBehalfOf": "person-4711", "tenant": "tenant-3",
                         "label": "visit-889", "sessions": 2, "speaker": true, "latestSeq": 41, "ackedSeq": 38,
                         "expiresAtMs": null } ] }

POST /v1/admin/dictations/{id}/end
{ "reason": "visitClosed" }                                          # optional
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
               "language": "en", "recogniser": "…", "confidence": 912, "doubt": {…}, "gaps": [], "times": [] } } },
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
Shruti-Sha256: <hex of the WAV body>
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

## A part's label and when it was said

A client may put two things on a `cut`: `label` (up to 32 letters, digits, `-` or `_`; the host defines what it means,
who spoke, say) and `saidAtMs` (the wall time of the part's first sample, as the client measured it). The hub keeps
them and adds them to that part's phrase event, for every session and in the committer's pull. shruti-browser sends
`saidAtMs` on every cut, and `label()` cuts the open part and labels the parts after it.

Failures of forwarded sound reach the committer as `{ "kind": "soundNotForwarded", "dictationId", "part", "why" }`, `why`
one of `holdExpired`, `spoolFull`, `spoolFailed`.

## Coming next

- **Speaker turns from the recogniser** (`turns: [{ fromWord, toWord, label, confidence? }]`), through the recogniser
  router, as the recogniser gave them.
- After a hub restart, a rebuilt dictation's list entry has no profile, tenant or label yet.
