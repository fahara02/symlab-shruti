# Recognisers

A recogniser is anything that implements `shruti_hear::Recognise`: it hears one clip in one language
with a word list, within a budget, and answers with text or a typed `HearFailure`. The contract is
written on the trait, and `shruti_hear::contract::check` proves it for any implementation. Shruti
ships two kinds:

- **On this computer**: `shruti_native::NativeRecogniser` runs sherpa-onnx, whisper.cpp or ONNX
  Runtime in a supervised worker process. See [native.md](native.md).
- **On a server**: `shruti_hear::HttpRecogniser`, below. It needs no model on the computer and works
  out of the box with any server that speaks the Whisper-style transcription interface.

Not certified, not a medical device, no claim of compliance with any standard.

## Using a cloud or network recogniser

`HttpRecogniser` is behind the cargo feature `http` of `shruti-hear`:

```toml
shruti-hear = { version = "0.1", features = ["http"] }
```

It speaks the interface that hosted OpenAI-compatible services, whisper.cpp's server, faster-whisper
servers and others serve: `POST {address}/v1/audio/transcriptions` with a multipart form, answered
with JSON.

```rust
use shruti_core::DurationMs;
use shruti_hear::{HttpRecogniser, HttpSettings, Secret};

// The host reads the key from wherever it keeps secrets; the library reads no environment.
let key = Secret::new(key_from_the_host)?;
let settings = HttpSettings::new("https://speech.example", "whisper-1")?
    .with_key(key)
    .with_word_times(true)
    .with_connect_timeout(DurationMs(3_000));
let mut recogniser = HttpRecogniser::new(settings)?;
recogniser.set_dictation_id(Some("dictation-0001"))?;
// Give it to the driver under the name the settings use for it:
// world.recognisers.insert("server".to_owned(), Box::new(recogniser));
```

### What is sent

| Form field | Value |
|---|---|
| `file` | The clip as a WAV file: 16-bit mono PCM at the clip's own rate (`clip.wav`, `audio/wav`). |
| `model` | The model name of the settings. |
| `language` | The language's code without its region (`en-GB` is sent as `en`). Always sent: the server never guesses the language. A code that is not 2 to 8 letters is refused before sending. |
| `prompt` | The language's word list, whole words joined with `, `, at most `with_prompt_chars_max` characters (600 by default; 0 sends no prompt). Words with control characters are left out. |
| `response_format` | `verbose_json`. A server that refuses it is asked again for `json` within the same budget, and is asked for `json` from then on (no word times). |
| `timestamp_granularities[]` | `word`, when `with_word_times(true)`. |

Headers: `Authorization: Bearer <key>` when a key is set; each `with_header` header; and
`Idempotency-Key: <dictation id>-<request key>` when the host set a dictation id. The request key is
`HearWish::request_key`, the same for the same part, recogniser, language and sound, also after a
rebuild, so a request made again after a crash is known to a provider that takes such keys. Without
a dictation id no such header is sent: the key alone would be the same for the same sound in two
dictations.

### The budget is a hard deadline

Connecting (TLS included), sending and reading all end by the request's budget; connecting also ends
by `with_connect_timeout` (5 s by default). A server too slow is answered `TimedOut` at the budget.
An answer is read up to `with_answer_bytes_max` bytes (1 MiB by default); a longer one is `Broken`. A
clip over `with_sound_bytes_max` bytes (25 MiB by default) is refused before it is sent.

### Failures

| What happened | `HearFailure` | The core counts it as |
|---|---|---|
| Empty clip (refused before anything is sent) | `EmptyClip` | refused |
| 4xx, other than below; a language code or clip size not sendable | `Refused` | refused |
| 401, 403, 404, 429; 5xx; connection refused or reset; host not found; TLS failure | `Unavailable` | unavailable |
| The budget ran out; 408 | `TimedOut` | error |
| Not JSON, no `text`, an answer too long, a broken exchange, a redirect | `Broken` | error |
| Anything else | `Error` | error |

### Word times

When the server gives `words[].start` and `words[].end` (seconds), they become `shruti_core::WordTime`
in milliseconds from the start of the clip. If one word has no readable time, none is kept. The
driver passes the times on (`WishAnswer::HeardTimed`) only when they fit the text: one per word
(words parted by spaces), never running backwards, inside the clip (a time a little past the end is
brought back to it). Times that do not fit are dropped and the text is answered alone, so a server
that counts words its own way never costs the text.

### Privacy and keys

- No sound, word, heard text or key goes into a log, an error or a `Debug` form. Keys and the values
  of extra headers are `Secret`: its `Debug` says `redacted` and it has no `Display`. The HTTP client
  logs (through the `log` crate, if the host installs a logger) only the method, the address and a
  list of headers known not to be secret.
- The library never reads the environment: no key, no proxy. Requests go straight to the server.
- Plain `http://` is allowed to this computer (`localhost`, `127.x.x.x`, `[::1]`) only. A server on
  the local network over plain `http://` needs `allow_plain_http(true)`, and the sound then crosses
  the network unencrypted. Prefer `https://`.
- TLS is rustls on *ring*, checking certificates against the system's trusted roots, so a server with
  a certificate from a local authority the computer trusts works.

### Servers

- **Hosted services** with this interface: the address of the service, its model name, a key.
- **whisper.cpp's server**: start it with `--inference-path /v1/audio/transcriptions`, or keep its
  own path and call `with_path("/inference")`. Its `verbose_json` holds segments; word times come only
  from servers that give `words`.
- **faster-whisper servers** that serve this interface: the address and the model name they list.

A path other than `/v1/audio/transcriptions` is set with `with_path`, for servers that serve the
interface under another prefix.

### Testing a recogniser of your own

Run `shruti_hear::contract::check` against it with a clip of speech. The tests of `HttpRecogniser`
do so against a fake server started inside the test (`crates/shruti-hear/tests/http`).
