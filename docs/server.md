# The Shruti server

`shruti-server` runs Shruti for many people at once. Browsers, phones and other servers send it sound; it sends back
the words, the form filling in, and the questions to answer. It speaks gRPC, WebSocket, server-sent events and plain
HTTP, over HTTP/1.1 and HTTP/2, with or without TLS, all on one port. It lets nobody in until you say who may come.

Not certified; no claim of compliance with any standard.

## Contents

1. [Try it in 60 seconds](#try-it-in-60-seconds)
2. [How it fits together](#how-it-fits-together)
3. [Choosing a transport](#choosing-a-transport)
4. [Hooking it into your own server](#hooking-it-into-your-own-server)
5. [Security](#security)
6. [Running behind your own API service](#running-behind-your-own-api-service)
7. [Running it for real](#running-it-for-real)
8. [Draining before a restart](#draining-before-a-restart)
9. [The config file](#the-config-file)
10. [The transports in detail](#the-transports-in-detail)
11. [Monitoring, health and limits](#monitoring-health-and-limits)
12. [Clients](#clients)
13. [Containers](#containers)
14. [Building and testing](#building-and-testing)

## Try it in 60 seconds

```sh
cargo run --release -p shruti-serve --bin shruti-server -- --demo
# shruti-server: listening address=127.0.0.1:7700
# shruti-server: console url=http://127.0.0.1:7700/
```

Open the URL. Press **Try without a microphone**: the demo has no speech model, so a stand-in "recogniser" hears a
few scripted sentences about a pump inspection, one per part, and the rule placer puts them into the form. Press
**Start with the microphone** to stream real sound from your browser (the stand-in still answers with its script, but
you see the whole path: sound in, phrases, the form, questions, the numbers along the bottom).

The demo listens on this computer only, lets every caller there in, keeps everything in memory, and sends nothing
anywhere. Stop it with Ctrl-C.

## How it fits together

```mermaid
flowchart LR
  subgraph clients[Clients]
    B[Browser console<br/>or your web app]
    M[Mobile or desktop app]
    S[Another server]
  end
  subgraph server[shruti-server]
    L[One listener<br/>HTTP/1.1 + HTTP/2<br/>plain or TLS]
    T[Transports<br/>gRPC · WebSocket · SSE · long poll]
    H[Hub<br/>dictations, roles, resume]
    J[(Journal<br/>memory or files)]
    W[Recognisers & placer<br/>native worker · HTTP · rules · AI]
  end
  B -- WebSocket --> L
  M -- gRPC --> L
  S -- SSE / long poll / gRPC --> L
  L --> T --> H
  H --> J
  H --> W
```

- **The hub** (`crates/shruti-server`) holds the dictations. Each one is the Shruti engine (`shruti-core`) driven
  with recognisers and a placer. Several clients can attach to one dictation: one **speaker** sends sound, **editors**
  answer questions and fix fields, **viewers** watch.
- **The transports** (`crates/shruti-serve`) are thin adapters around one session type, so they all behave alike:
  the same test suite runs against every one of them through real sockets.
- **The journal** writes every step's events before anyone sees them. With a file journal, a restarted server
  rebuilds its dictations and clients pick up where they were.
- **Recognisers** turn a part of sound into words: a native model in a supervised worker process (a crash comes back
  as a failed hearing, and the worker restarts), a transcription server over HTTP, or the scripted stand-in.
- **The placer** decides where heard words go: rules on this computer, or an AI model. Either way it can only point at
  words that were heard; the engine writes the text.

## Choosing a transport

| You are building | Use | Why |
|---|---|---|
| A web page that records from the microphone | **WebSocket** (`/v1/ws`) | One socket both ways, sound as binary messages, works in every browser. The console uses it. |
| A mobile or desktop app, or a service in Go, Java, C#, Python … | **gRPC** (`shruti.v1.Hub`) | Typed messages from the proto file in your language, HTTP/2 streams, reflection for tools. |
| A web app that only shows or edits (no microphone) | **Server-sent events** + `POST` | Plain HTTP, works through most proxies, resumes with `Last-Event-ID`. |
| Something behind a proxy that breaks streams, or a very simple client | **Long polling** + `POST` | Ordinary request and response, nothing held open longer than 30 s. |
| Your own Rust server | **In process** | No network at all: use the hub and sessions directly (below). |

Every transport carries the same messages (`docs/protocol.md`) and keeps the same promises: every client sees every
event once and in order, a client that loses its connection resumes after the last event it has, and a slow client
never holds up the dictation.

## Hooking it into your own server

**Merge the router into your axum app.** `shruti_serve::router(served)` is an `axum::Router` with every transport on
it:

<!-- sketch -->
```rust
use std::sync::Arc;
use shruti_serve::{Access, Metrics, ServeOptions, Served, ServedParts, TransportLimits, router};
use shruti_server::{Hub, HubParts, RandomIds};

let metrics = Arc::new(Metrics::new());
let access = Arc::new(Access::deny_all().allow_local()); // or your own Identify + Authorise
let mut parts = HubParts::new(settings, Box::new(my_worlds), Box::new(RandomIds));
parts.authorise = access.clone();
parts.observe = metrics.clone();
let (hub, _recovery) = Hub::start(parts)?;
let (stop, shutdown) = tokio::sync::watch::channel(false);
let served = Served::new(ServedParts {
    hub, identify: access, limits: TransportLimits::default(), shutdown,
    ticker: Arc::new(tokio::sync::Notify::new()), metrics, options: ServeOptions::default(),
});
let app = my_router.merge(router(Arc::clone(&served)));
tokio::spawn(shruti_serve::ticker::run(served, clock)); // ticks deadlines
```

`Identify` names the caller from your own authentication (a session cookie, a token, a client certificate);
`shruti_server::Authorise` decides what that caller may do. Run the ticker so deadlines are kept.

**Use the hub in process.** `hub.connect(caller, hello)` gives a `Session`; `session.send(message)` returns the
engine's answer; `session.on_ready(callback)` tells you when to `pull` the next message. Sending can wait while a
recogniser hears, so in async code use `shruti_serve::Link`: it runs the hub's calls on the blocking pool and gives
`link.send(…).await` and `link.ready().await`. Call `hub.tick()` at `hub.next_deadline()`.

**Or talk to it over the wire**, from any language, with any of the transports.

## Security

- **Nobody gets in by default.** Without an `[authorise]` section every hello and `Describe` is refused. With
  `mode = "tokens"` each bearer token belongs to a principal with roles; with `mode = "allow-local"` (development
  only) every caller from this computer may do everything.
- **Roles are checked on every message.** A speaker sends sound and every command, an editor the person's commands
  (language, focus, undo, answer, edited), a viewer nothing. The hub asks your authorisation hook for every hello and
  every message, so withdrawing a right ends the session at its next message.
- **A dictation's id is a key.** It is 128 random bits; an HTTP session id is another 128 bits and works only for the
  caller that opened it.
- **What is logged:** one line per event on the error output: addresses, counts, profile names, the kind of placer,
  whether heard words leave the computer. Never heard text, sound, tokens, principals or file paths.
- **What leaves the computer:** nothing, unless you configure it. An HTTP recogniser sends sound to its server; an AI
  placer sends the heard words to its model's provider. The start log says
  `heard-words-leave-this-computer` or `heard-words-stay-on-this-computer`. Keys are read from environment variables
  the config names, never written in the file and never logged.
- **The console page** is one file with its script inside, a strict content security policy, and connections to this
  server only. It is served only when the config turns it on (by default only with `allow-local`).
- **TLS** is rustls with ring, offering HTTP/2 and HTTP/1.1 by ALPN. Put certificate and key paths on a listener.
- **An unknown caller holds nothing.** A WebSocket upgrade without a known token gets 401 before the upgrade, a gRPC
  session `UNAUTHENTICATED` before its hello, `POST /v1/sessions` 403 before its body is read. The `Bearer` scheme is
  read in any case.
- **Browsers.** With `allow-local` every request must name a loopback host (`localhost`, `127.0.0.1`, `[::1]`), so a
  page elsewhere cannot reach the server through a name that points to this computer, and a WebSocket must come from
  a page of this server (its `Origin` the same host and port). With tokens, list the web origins whose pages may open
  a WebSocket (`allowed_origins`); when the list is empty the origin is not checked, as the token decides.
- **Connections are taken back.** A connection with no request, stream or socket under way for the idle time
  (60 s) is closed; one peer address holds at most 256 connections; every WebSocket is pinged every 30 s and closed
  when it sent nothing by the next ping.
- **An HTTP session** is bound to the principal that opened it and keeps the person it acts for: a resume attaches
  again as both. A resume the hub refuses ends the session; the client opens a new one. It is dropped after
  `http_idle_seconds` with no request, poll or message written to its stream, which detaches its client.
- **Quotas per principal:** `dictations_per_principal_max` (16) and `sessions_per_principal_max` (64) in `[hub]`,
  counted per authenticated principal (a service that opens dictations for many people needs higher values).
- **HTTP recognisers** get a hash of the dictation's id in their `Idempotency-Key`, never the id itself.

## Running behind your own API service

Often your own service already knows who its users are, and Shruti should not keep a list of them. Give the service
one identity and let it act for its users:

```toml
[authorise]
mode = "tokens"
[[authorise.tokens]]
principal = "api"                       # your service, the only token
token_env = "SHRUTI_TOKEN_API"
roles = ["speaker", "editor", "viewer", "delegate"]
```

- **Delegation.** The service names the person in its hello: `{ "kind": "open", "profile": "inspection",
  "role": "speaker", "onBehalfOf": "user-4711" }` (gRPC: `Hello.on_behalf_of`). Only a token whose roles include
  `delegate` may do this; any other is refused as not allowed. Use your own ids for people, not their names: the hub
  never logs either, but the id is what you will revoke by.
- **Roles.** The token's roles are the most any of its sessions can have. Your service decides, per person, which role
  to ask for: the person dictating as `speaker`, a reviewer as `editor`, a screen on the wall as `viewer`.
- **Revocation.** `hub.revoke(name, dictation)` ends the sessions where either name matches: revoke `user-4711` and
  only that person's sessions end; revoke `api` and every session of the service ends. In process, your own
  `Authorise` hook sees both names on every message and can refuse at any time.
- **On restart.** With `keep = "memory"` (the default) a restart forgets every dictation: clients that attach again are
  told `gone` and start a new one, and nothing was ever written to disk. With `keep = "files"` the hub rebuilds every
  dictation that has not expired; the speaker is told where to send sound again from, and other clients resume after
  the last event they have.

## Running it for real

```sh
cargo build --release -p shruti-serve                       # target/release/shruti-server
shruti-server --config shruti.toml --check-config           # every problem at once, then exit
SHRUTI_TOKEN_DESK=… shruti-server --config shruti.toml
```

- `--check-config` reads the file and the environment variables it names and checks everything it can without
  starting anything: exit 0 when good, 2 with every problem otherwise.
- Ctrl-C (SIGINT) or SIGTERM drains the server and stops it with exit 0 (next section); a second one stops it at
  once, still with exit 0 and its journal whole. Dictations stay in the journal; with a file journal the next start
  rebuilds them.
- Exit codes: 0 stopped, 2 config, 3 could not start (an address taken, TLS files unusable, the journal folder).

## Draining before a restart

A restart or a deploy should cost a client a pause, not a failure. On SIGTERM or SIGINT, or `POST /v1/admin/drain` on
the admin listener (token and peer checked like every admin call; body optional, `{ "graceMs": 15000 }` to choose the
grace, at most 10 minutes; answers `202 { "draining": true, "graceMs": … }`), the server drains:

1. `GET /readyz` answers 503 at once, so a proxy or orchestrator sends no new connection; `GET /healthz` stays 200.
2. A new session (open or attach) or a new dictation is refused as `draining` with `retryAfterMs`: a WebSocket or
   gRPC `refusal` (`REFUSAL_KIND_DRAINING`, `retry_after_ms`), HTTP `503` with `Retry-After` and
   `{ "kind": "refusal", "refusal": { "kind": "draining", "retryAfterMs": 1000 } }`, and the admin open `503`
   `{ "problem": "draining", "retryAfterMs": 1000 }`.
3. Every session gets `{ "kind": "goAway", "retryAfterMs": 1000 }` as its last message, before its socket closes
   (WebSocket close code 1012, "service restart", a moment after it), its event stream ends, or in the answer to its
   next poll. A client attaches again to the same URL after `retryAfterMs`, after the last event it has; it is not a
   failure. A client that does not know `goAway` sees the close and reconnects as before.
4. A hearing under way gets `[server] drain_grace_seconds` (default 20) to end, so its phrase is journalled. The
   committer's hold and the spool of forwarded sound keep their files for the next start.
5. The listeners stop (open connections get `shutdown_seconds`), the journal is held a moment so no record is half
   written, and the process ends with 0. A hearing that outlives the grace, or a second signal, ends the process at
   once, with the journal held.

The next start rebuilds every dictation from its journal before it listens and logs how long that took
(`journal rebuilt=20 expired=0 broken=0 ms=56`) and when it was ready (`ready ms=62`; `shruti_ready_seconds`). A
client resuming with its last event gets exactly the events after it, and its speaker is told to send sound again
from the first part without a phrase (`sendAgainFrom`); a part sent again is heard once.

## The config file

TOML. Unknown keys are refused, so a misspelt key is reported, not ignored.

```toml
[server]
listen = [
  { address = "127.0.0.1:7700" },
  { address = "0.0.0.0:7443", certificate = "/etc/shruti/certificate.pem", key = "/etc/shruti/key.pem" },
]
console = false              # the console page at /; default: on only with allow-local
metrics_address = "127.0.0.1:9100"  # optional: /metrics, /healthz, /readyz alone, no caller check
shutdown_seconds = 10        # grace for open connections on shutdown
drain_grace_seconds = 20     # on SIGTERM or POST /v1/admin/drain: time for hearings under way to end
hello_seconds = 10           # a client's hello must come within this
send_seconds = 10            # a client that does not take a message within this is dropped
message_bytes_max = 1048576  # the largest message a client may send
channel_messages_max = 64    # messages in flight to one client
http_sessions_max = 1000     # sessions of server-sent events and long polling at once
http_idle_seconds = 60       # such a session with no stream and no request is dropped
connections_max = 10000
handshake_seconds = 10       # TLS handshake and request headers
blocking_threads_max = 128   # threads for the hub's calls (a cut waits while it is heard)
allowed_origins = []         # web origins (scheme://host[:port]) whose pages may open a WebSocket
idle_seconds = 60            # a connection with nothing under way is closed
connections_per_peer_max = 256  # connections at once from one address
websocket_ping_seconds = 30  # a WebSocket silent until the next ping is closed

[hub]                        # every value optional; the hub's defaults otherwise
dictations_max = 100
kept_sound_ms_total_max = 6000000
sessions_max = 8
queue_messages_max = 1024
resume_events_max = 512
speaker_takeover = false
dictations_per_principal_max = 16
sessions_per_principal_max = 64

[journal]
keep = "files"               # or "memory" (the default): a restart loses every dictation
folder = "/var/lib/shruti/journal"
expiry_seconds = 120         # a dictation with no client is ended and its journal deleted after this

[authorise]
mode = "tokens"              # or "allow-local"
[[authorise.tokens]]
principal = "desk-1"
token_env = "SHRUTI_TOKEN_DESK"
roles = ["speaker", "editor", "viewer"]   # also "delegate" (may act for named people) and "metrics"

[recognisers.local]          # a supervised worker process with its model (docs/native.md)
kind = "native"
worker = "/usr/local/bin/shruti-native-worker"
arguments = ["--engine", "whisper", "--model", "/models/ggml-base.en.bin"]
start_seconds = 60

[recognisers.remote]         # a server of the Whisper-style transcription interface
kind = "http"
url = "https://transcription.example.org"
model = "whisper-1"
key_env = "SHRUTI_HTTP_KEY"
word_times = true

[recognisers.cloud]          # any server that takes a WAV file and answers JSON (docs/recognisers.md)
kind = "http-json"
url = "https://speech.example/v1/speech-to-text"
key_env = "SHRUTI_SPEECH_KEY"
key_header = "x-api-key"    # default "Authorization", whose prefix defaults to "Bearer "
key_prefix = ""
body = "multipart"           # or "raw" (the default): the WAV is the whole body, values in the query
file_field = "file"          # multipart only; file_name defaults to "audio.wav"
language = { sent = "form", name = "language_code" }  # left out: the language is not sent
language_codes = { en = "eng" }                        # else the code without its region
fields = [{ sent = "form", name = "model_id", value = "model-name" },
          { sent = "form", name = "temperature", value = "0" }]
language_fields = { en = [{ sent = "form", name = "numbers_format", value = "digits" }] }
word_list = { sent = "form", name = "keyterms" }       # one field per word; left out: not sent
word_list_off = ["bn"]
word_list_max = 100
answer = { text = "text", words = "words", word_text = "text", word_type = "type",
           word_type_word = "word", word_type_spacing = "spacing", word_logprob = "logprob",
           word_start = "start", word_end = "end" }
# answer may also name word_confidence (0 to 1), provisional and silence (flags), and
# word_speaker (each word's speaker label: the server's own diarization, for [kantha])

[recognisers.stand-in]       # scripted words, part after part: to try the server without a model
kind = "scripted"
texts = ["valve two is closed", "pressure reads twelve bar"]

[recognisers.live]           # a streamer: live words while the speaker speaks (live pass only)
kind = "soniox"              # or "scribe-realtime"
key_env = "SHRUTI_STREAM_KEY"
live = true                  # required: a streamer reads live words and hears no part for the record
# model = "..."              # the service's own default when left out
# address = "wss://..."      # another address (a proxy); plain ws:// only to this computer
keyterms_max = 100           # the most key terms each stream is sent (the language's words)
daily_seconds = 36000        # optional: seconds of sound a day it may be sent
tenant_daily_seconds = 7200  # optional: seconds a day for one tenant
skip_silent = true          # a part with no speech-like sound is answered empty, no member asked (off unless set)

[kantha]                     # optional, cargo feature `kantha`: speakers on parts and words
command = "/usr/local/bin/kantha-sidecar"   # optional: Kantha's sidecar; left out, none
arguments = []               # its arguments
budget_ms = 2000             # one part's diarization, 100 to 30000; a phrase never waits for it
queue_max = 4                # parts waiting for the sidecar, 1 to 64; a part that finds it full has none
join_gap_ms = 0              # one speaker's turns this close become one, up to 10000

[profiles.inspection.settings]   # the settings of docs/javascript.md, in TOML
language = "en"
languages = [{ code = "en", scripts = ["latin"] }]
recognisers = [{ name = "local" }, { name = "remote", fallback = true }]
layout = { fields = [{ id = "valves" }, { id = "readings" }, { id = "notes" }] }
placement = true
# hearUnvoiced = "skip"          # the hub's: a part the client heard no voice in asks no recogniser
                                 # ("ask", the default, hears it with no word list); see docs/host-api.md

[[profiles.inspection.fields]]   # how fields are said, for the placer (optional)
id = "valves"
other_names = ["valve section"]
terms = ["valve"]

[profiles.inspection.placer]     # optional: "rules" is the default when the settings place
ai = "anthropic"                 # or "openai" (any OpenAI-compatible server: give base_url and model)
key_env = "SHRUTI_ANTHROPIC_KEY"
fallback = "rules"               # the rule placer takes over when the model fails
```

- Every recogniser a profile names must be configured. A native worker starts once and is shared by every dictation,
  one clip at a time; an HTTP recogniser is made per dictation and sends `Idempotency-Key: <dictation id>-<request
  key>`, so a repeated request is not transcribed twice.
- An `http-json` recogniser is made per dictation, from settings checked when the config is read: a setting it cannot
  send (a form field for a raw body, a bad header name, an answer path with a space) is a problem of the config,
  named by its key and never showing a secret. A recogniser's `shortestMs` in a profile's settings keeps parts shorter
  than that from it.
- One recogniser may set `live = true`: it reads live words for profiles with `liveWords = true`.
- A `setu` router sets a member whose key is refused aside for `auth_cool_down_seconds` (600 unless set), and one
  whose quota is used up for its `Retry-After`, for every dictation; see [Why a recogniser fails](#why-a-recogniser-fails).
- A streamer (`kind = "scribe-realtime"` or `"soniox"`) hears each open part's sound as it arrives, over one socket
  per part, and the hub reads its words at each reading of live words (settled and moving, as from any live
  recogniser). It must say `live = true`; no profile and no `setu` router may name it. Its pushes never wait: when the
  service falls behind, sound is dropped from the live pass only and counted. A cut lets the part's stream go at once
  (the record path hears the part), and the next part opens a stream of its own. The kill switch
  (`POST /v1/admin/live`) stops it at once, and a dictation whose sound would go over `daily_seconds` or
  `tenant_daily_seconds` streams no more and shows no live words; its phrases still come. The key is read from
  `key_env` and never shown.
- Without `fields`, the placer describes every field that takes words from the layout: its id as the heading, its
  `names` as other names, its `words` as terms.
- An AI placer is used only when a profile names one; the binary is built with the cargo feature `ai-placers` (on by
  default).
- `[sankshep]` (off unless `enabled = true`; gated) takes compressed parts from browsers and decodes them in a
  supervised sidecar (`decoder`, `pinned`, `timeout_ms`, `restarts_max`, `store_bytes_max`). A `scribe` or `deepgram`
  recogniser's `accepts` (`["pcm16", "ogg-opus"]` by default, from the providers' documentation) says whether it may be
  sent a part's Ogg file as it is. See [sankshep.md](sankshep.md) and [sankshep-providers.md](sankshep-providers.md).
- `[kantha]` turns speakers on: after each phrase, every session gets the part's `speakers` (who spoke its words,
  `docs/protocol.md`), worked out with Kantha's resolver from the cut's `label`, the recogniser's own speaker turns
  (a recogniser with `diarize = true`, or an `http-json` one with `answer.word_speaker`, `docs/recognisers.md`) and,
  with `command`, Kantha's sidecar, which is supervised (restarted with a growing pause) and fed through a bounded
  queue: a sidecar that is missing, busy or failing gives no turns, at once. A phrase never waits for any of it.
  Without the section no `speakers` message is sent, and a recogniser's `diarize` is refused. The binary is built
  with the cargo feature `kantha` (off by default: `cargo build -p shruti-serve --features kantha`); one built without
  it refuses the section. Kantha 1 comes from crates.io.

## The transports in detail

The caller is named by `Authorization: Bearer <token>` (on WebSocket from a browser: the protocol `bearer.<token>`),
or by the peer's address with `allow-local`. The messages are those of `docs/protocol.md`; `docs/openapi.yaml`
describes the HTTP endpoints.

### gRPC

```sh
grpcurl -plaintext -H "authorization: Bearer $TOKEN" 127.0.0.1:7700 list           # reflection: no proto needed
grpcurl -plaintext -H "authorization: Bearer $TOKEN" 127.0.0.1:7700 shruti.v1.Hub/Describe
grpcurl -plaintext -H "authorization: Bearer $TOKEN" -d @ 127.0.0.1:7700 shruti.v1.Hub/Session <<'EOF'
{ "hello": { "open": { "profile": "inspection", "role": "ROLE_SPEAKER" } } }
{ "command": { "ask": 1, "cut": { "part": 0, "partStart": "0", "length": "16000" } } }
{ "sync": { "ask": "2" } }
EOF
```

The first envelope is the hello; a refusal is a `refusal` envelope and the stream ends. A bad envelope ends the stream
with `INVALID_ARGUMENT`. When the client ends its half it leaves; the stream ends once its session is detached.

### WebSocket

```sh
websocat -H "Authorization: Bearer $TOKEN" --protocol shruti.v1 ws://127.0.0.1:7700/v1/ws
{"kind":"open","profile":"inspection","role":"speaker"}
{"kind":"command","ask":1,"command":{"kind":"sound","part":0,"partStart":0,"offset":0,"pcm16le":"AAABAA=="}}
{"kind":"command","ask":2,"command":{"kind":"cut","part":0,"partStart":0,"length":2}}
{"kind":"sync","ask":3}
```

Sound may also be a binary message: `ask` (8 bytes), `part` (4), `partStart` (8), `offset` (8), then the samples, all
little-endian. A message that does not fit gets `{ kind: "problem", path, problem }` and the socket closes with 1007.
Over HTTP/2 the socket is an extended CONNECT stream on the same path.

### Server-sent events and long polling

```sh
curl -s -d '{"kind":"open","profile":"inspection","role":"speaker"}' http://127.0.0.1:7700/v1/sessions
# 201 {"session":"6f1c…","welcome":{"kind":"welcome","dictationId":"…","role":"speaker","latestSeq":1}}
curl -sN http://127.0.0.1:7700/v1/sessions/6f1c…/events                   # a stream of events
curl -s "http://127.0.0.1:7700/v1/sessions/6f1c…/events?after=1&wait=25"  # or: long polling
curl -s -d '{"kind":"command","ask":1,"command":{"kind":"cut","part":0,"partStart":0,"length":16000}}' \
  http://127.0.0.1:7700/v1/sessions/6f1c…/commands
# 200 {"kind":"answer","ask":1,"answer":{"kind":"taken"}}
```

| Request | Response |
|---|---|
| `POST /v1/sessions` with a hello | `201 { session, welcome }`; a refusal with 403, 404, 409 or 503 |
| `GET /v1/sessions/{session}/events` | `text/event-stream`, an `event` carrying its `seq` and a `snapshot` its `latestSeq` as the SSE `id`; with `Last-Event-ID: n` the session resumes after event `n`; a refused resume ends the session (403, 404, 409 or 503); one stream at a time, a new one ends the old |
| `GET …/events?after=<seq>&wait=<s>` | long polling: `{ messages: [...] }`, waiting at most `wait` (30 s at most) for a first one; when `after` is not the last event handed out, the session resumes after it, so a lost response loses nothing |
| `POST …/commands` with a command | 200 with its `answer` or `notAllowed`; 410 with `closed` when the session ended |
| `POST …/commands` with `{ kind: "sync", ask }` | 202; `synced` follows in the stream or the next poll |
| `POST …/sound` with a binary sound message | as a command |
| `DELETE /v1/sessions/{session}` | 204 once the client is detached |

## Monitoring, health and limits

`GET /metrics` on the main listener gives the numbers in the Prometheus text format to principals with the role
`metrics` only (`roles = ["metrics"]` on a token; with `allow-local`, every caller on this computer); any other caller
gets 403. `metrics_address` serves them (with the health checks) on a listener of its own with no caller check, for a
scraper on a private network.

| Series | What |
|---|---|
| `shruti_dictations_open`, `shruti_sessions{role}` | dictations held and sessions attached now |
| `shruti_steps_total`, `shruti_events_total{kind}` | steps, events by kind |
| `shruti_phrases_total`, `shruti_parts_not_heard_total{reason}` | phrases written, parts not heard |
| `shruti_hearings_total{recogniser,outcome}` | every hearing: answered, timedOut, refused (a key, quota or request refused), unavailable (a TLS handshake failed too), crashed, broken, error |
| `shruti_recogniser_faults_total{recogniser,kind,why}` | what the engine met: hearingFailed (why: auth, quota, tls, rejected, or the engine's refused, unavailable, error), answerRefused (phantom, foreignScript …), timedOut |
| `shruti_recogniser_failures_total{recogniser,why,status}` | every failure of a recogniser, a router's members under their own names: why (auth, quota, tls, rejected, unavailable, timedOut …) and the HTTP status when there was one |
| `shruti_placements_taken_total`, `shruti_placements_refused_total{why}`, `shruti_left_not_placed_total{why}`, `shruti_words_not_placed_total` | placement |
| `shruti_questions_asked_total`, `shruti_questions_answered_total` | questions |
| `shruti_sessions_too_slow_total{role}` | clients dropped for not reading fast enough |
| `shruti_journal_appends_total`, `shruti_journal_failures_total` | journal writes |
| `shruti_live_updates_total`, `shruti_live_flicker_total` | live words shown, and how often words already shown changed |
| `shruti_live_streams_opened_total`, `shruti_live_stream_failures_total`, `shruti_live_dropped_ms_total` | a streamer's live pass: streams opened, streams failed, sound dropped from it |
| `shruti_cut_to_phrase_ms`, `shruti_hearing_ms{recogniser}` | latency histograms, 10 ms to 30 s |
| `shruti_draining`, `shruti_drain_seconds`, `shruti_ready_seconds` | 1 while the server drains; the last drain's time, from its start to the end of the server; the time from the start to ready (journals rebuilt, listening, models loaded) |

### Why a recogniser fails

A provider's refusal of its key is not an outage, and the hub keeps them apart:

| What the provider did | `why` | `outcome` | What the hub does |
|---|---|---|---|
| 401, 403: the key refused (wrong, expired, not allowed the model) | `auth` | `refused` | a `setu` router sets the member aside for `auth_cool_down_seconds` (600 by default) and asks the next; a Nadi alert |
| 402, 429: a quota, rate or credit used up | `quota` | `refused` | a `setu` router sets the member aside for the provider's `Retry-After` (at most an hour), else `cool_down_seconds` |
| Any other 4xx: a bad request or sound | `rejected` | `refused` | the next recogniser is asked; the member is not held to blame |
| The TLS handshake failed: a certificate the trusted roots do not vouch for, or no trusted roots at all | `tls` | `unavailable` | as an outage; see [Containers](#containers) |
| No connection, a name not found, a time-out, 5xx | `unavailable` (`timedOut`) | `unavailable` (`timedOut`) | as today |

The status is kept beside the reason (`status="401"`). A part is never dropped for any of these: the engine reports
`hearingFailed` (counted under the same `why`) and the part ends typed, as for any failed recogniser. A router's
member that is set aside is set aside for every dictation (they share the router's spend book), so one bad key costs
one refused request, not one per dictation.

Each recogniser's failures of each reason are logged on one line: the first at once, then at most one a minute with the
count since the last, never a key, a header, an address or anything heard:

```text
shruti-server: recogniser-failing recogniser=scribe why=auth status=401 count=1
shruti-server: alert budget=recogniserAuth recogniser=scribe why=auth status=401 count=1
shruti-server: recogniser-failing recogniser=scribe why=auth status=401 count=37
```

A recogniser failing on its key also raises a Nadi alert with each such line ([nadi.md](nadi.md#alerts)).

No series holds heard text, sound, a token or a principal. In process, `Metrics::snapshot(Some(&hub))` gives the same
series as a map (a `_seconds` series in milliseconds).

The budgets (P1 to P17: click to first frame, speech to live words, part end to saved, back to resumed, samples
missing, duplicates, frame handling, restart to resumed, consent withdrawn to stopped, live-word churn, the devices'
stats) are on the same exposition with fixed buckets, and `[nadi]` in the config adds a bounded `site` label to them and
an optional OTLP/HTTP export (off by default):

```toml
[nadi]
site = "north-1"
[nadi.otlp]
endpoint = "http://127.0.0.1:4318"
every_seconds = 30
traces = true
```

Alerts (P6 samples lost, P7 duplicates that got through, P13 restart slower than 5 s) are logged, counted in
`shruti_alerts_total{budget}` and given to the committer's pull. See [nadi.md](nadi.md).

- `GET /healthz`: 200 while the process answers. `GET /readyz`: 200 once native models are loaded and no journal
  write has failed, 503 otherwise and while the server drains. Neither needs a caller or gives detail.
- **Everything is bounded:** each session's queue (a full one closes that session as `tooSlow`, the dictation never
  waits), the channel to each connection, the time a client has to take a message, message sizes, connections, HTTP
  sessions, blocking threads, and every wait (hello, handshake, headers, poll, shutdown).

## Clients

- **The console** at `/`: record, watch the form fill in, answer questions by clicking, see the numbers.
- **JavaScript/TypeScript**: `npm/shruti-client` (`@fhr-den/symlab-shruti-client`), no dependencies, WebSocket,
  server-sent events or long polling with resume and reconnection handled for you.
- **Python**: `examples/python/dictate.py` (standard library and `websockets`).
- **Anything with gRPC**: generate a client from `proto/shruti/v1/shruti.proto`, or explore with reflection.

## Containers

```sh
docker build -f crates/shruti-serve/docker/Dockerfile -t shruti-server .
docker build -f crates/shruti-serve/docker/Dockerfile --build-arg WORKER_FEATURES=whisper -t shruti-server .
```

The image is distroless, runs as a user without rights, and holds no model and no key.

The binary checks a provider's certificate against the system's trusted roots (the CA store), so an image of your own
on a slim base must install them; without them every call to a provider fails its TLS handshake, which shows as
`why="tls"` in the metrics and the log (see [Why a recogniser fails](#why-a-recogniser-fails)). The image above runs on
`gcr.io/distroless/cc-debian12`, which carries them. On a slim Debian base:

```dockerfile
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY shruti-server /usr/local/bin/
ENTRYPOINT ["/usr/local/bin/shruti-server"]
```

(`apk add --no-cache ca-certificates` on Alpine.) The compose example
(`crates/shruti-serve/docker/docker-compose.example.yml`, with `shruti.example.toml`) mounts the config and a model
read-only and keeps the journal in a volume. No image is published yet: build it
yourself with `docker build -f crates/shruti-serve/docker/Dockerfile .` (`.github/workflows/server-image.yml`
builds it by hand to prove the Dockerfile works). In a container, `--demo` would only let in callers from inside the
container (`allow-local`); use a config with tokens.

## Building and testing

```sh
cargo clippy -p shruti-serve --all-targets -- -D warnings
cargo test -p shruti-serve
cd npm/shruti-client && node --test test/*.test.js     # against target/debug/shruti-server
```

The build generates the gRPC code from the crate's copy of the proto file with a `protoc` it brings along;
`cargo xtask check` keeps that copy the same as `proto/shruti/v1/shruti.proto`.

- `tests/contract.rs` runs `shruti_server::contract` against every transport through real sockets on 127.0.0.1:
  gRPC (h2c, TLS), WebSocket (HTTP/1.1, HTTP/2, TLS), server-sent events (HTTP/1.1, HTTP/2, TLS), long polling
  (HTTP/1.1, HTTP/2).
- `tests/resume.rs` drops connections and resumes on each transport, also while a slow command still runs.
- `tests/binary.rs` runs the binary: whole dictations, the demo with its console, health and the rule placer,
  `--check-config`, nobody let in by default, logs without text or tokens, metrics, reflection, a graceful stop.
- `tests/idempotency.rs` checks the `Idempotency-Key` an HTTP recogniser sends from the server.
