# Recognisers

A recogniser is anything that implements `shruti_hear::Recognise`: it hears one clip in one language
with a word list, within a budget, and answers with text or a typed `HearFailure`. The contract is
written on the trait, and `shruti_hear::contract::check` proves it for any implementation. Shruti
ships two kinds:

- **On this computer**: `shruti_native::NativeRecogniser` runs sherpa-onnx, whisper.cpp or ONNX
  Runtime in a supervised worker process. See [native.md](native.md).
- **On a server**: `shruti_hear::HttpRecogniser`, below. It needs no model on the computer and works
  out of the box with any server that speaks the Whisper-style transcription interface.
  `shruti_hear::HttpJsonRecogniser` is set up for any other server that takes a WAV file and
  answers JSON.

Not certified; no claim of compliance with any standard.

## Using a cloud or network recogniser

`HttpRecogniser` is behind the cargo feature `http` of `shruti-hear`:

```toml
shruti-hear = { version = "0.1", features = ["http"] }
```

It speaks the interface that hosted OpenAI-compatible services, whisper.cpp's server, faster-whisper
servers and others serve: `POST {address}/v1/audio/transcriptions` with a multipart form, answered
with JSON.

<!-- sketch -->
```rust
use shruti_core::DurationMs;
use shruti_hear::{HttpRecogniser, HttpSettings, Secret};

// The host reads the key from wherever it keeps secrets; the library reads no environment.
let key = Secret::new(key_from_the_host)?;
let settings = HttpSettings::new("https://speech.example", "whisper-1")?
    .with_key(key)
    .with_word_times(true)
    .with_connect_timeout(DurationMs(3_000))?;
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
| `response_format` | `verbose_json`. A server that refuses it with 400, 415 or 422 and a body that names the response format (`response_format`, `response format` or `verbose_json`) is asked again for `json` within the same budget, and is asked for `json` from then on (no word times). Any other refusal (413 for a clip too large included) is answered at once: the clip is never uploaded again. |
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

Every setting is checked when it is set, and is `Err(HttpSetupError::BadLimit)` out of range:
`with_connect_timeout` 1 ms to a minute, `with_answer_bytes_max` 1 byte to 64 MiB,
`with_sound_bytes_max` 1 byte to 1 GiB, `with_prompt_chars_max` 0 to 8 192. Plain `http://` goes
to this computer only (the name `localhost`, or a loopback address such as `127.0.0.1` or
`[::1]`; never a name that only starts like one, such as `127.host.example`), unless
`allow_plain_http(true)`.

### Failures

| What happened | `HearFailure` | The core counts it as |
|---|---|---|
| Empty clip (refused before anything is sent) | `EmptyClip` | refused |
| A language code or clip size not sendable | `Refused` | refused |
| 401, 403: the key refused | `Auth { status }` | refused |
| 402, 429: a quota, rate or credit used up | `Quota { status, retry_after_s }` (from `Retry-After`) | refused |
| Any other 4xx (a bad request or sound) | `Rejected { status }` | refused |
| A TLS handshake that failed (a certificate not trusted, or no trusted roots) | `Tls` | unavailable |
| 5xx; connection refused or reset; host not found | `Unavailable` | unavailable |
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

### Speaker turns (diarization)

Some recognisers can say who spoke each word. With a hub's speakers on (`[kantha]`, `docs/server.md`), such a
recogniser's speaker turns are passed through as it gave them (`Recognise::hear_diarized`, `shruti_hear::Diarized`):
runs of words with the recogniser's own label, which mean the same speaker only within that request. Kantha's resolver
turns them into the dictation's speakers; a host's `label` wins over them. Off unless a recogniser is set to:

| Recogniser | Config | What is asked | What is read |
|---|---|---|---|
| `scribe` (ElevenLabs Speech to Text, batch) | `diarize = true` | the form field `diarize=true` | each word's `speaker_id` (`speaker_0`, …) |
| `deepgram` (pre-recorded) | `diarize = true`, `diarize_model = "latest"` (the default; `v1`, `v2`) | the query `diarize_model=…` (never the deprecated `diarize=true`, and never both: Deepgram refuses that) | each word's `speaker` (0, 1, …) and `speaker_confidence` (0 to 1) |
| `http-json` | `answer.word_speaker = "<path in a word>"`, and a fixed field that asks the server for it (`fields`) | what the fixed field says | each word's label at the path (a string, or a whole number) |
| `openrouter`, `http`, `native` | none | | |

Turns come only with words that are the text's words one by one; a label that is not 1 to 64 ASCII letters, digits,
`-`, `_`, `.` or `:` is left out. A part's turns become samples through the phrase's word times, so a recogniser that
gives no word times gives no turns. Sources: ElevenLabs,
<https://elevenlabs.io/docs/api-reference/speech-to-text/convert>; Deepgram,
<https://developers.deepgram.com/docs/diarization>. A provider's diarization may cost more: ask for it only where it
is used.

### Privacy and keys

- No sound, word, heard text or key goes into a log, an error or a `Debug` form. Keys and the values
  of extra headers are `Secret`: its `Debug` says `redacted` and it has no `Display`. The HTTP client
  logs (through the `log` crate, if the host installs a logger) only the method, the address and a
  list of headers known not to be secret.
- The library never reads the environment: no key, no proxy. Requests go straight to the server.
- Plain `http://` is allowed to this computer (`localhost`, a `127.x.x.x` or `[::1]` address)
  only. A server on the local network over plain `http://` needs `allow_plain_http(true)`, and the sound then crosses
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

## Any server that takes a WAV file and answers JSON

`HttpJsonRecogniser` (feature `http`) is set up rather than written: `HttpJsonSettings` says how the
sound, the language, the key, fixed fields and the word list are sent, and where in the JSON answer
the text and the words are. It keeps every rule of `HttpRecogniser`: the budget is a hard deadline,
plain `http://` goes to this computer only unless allowed, the bytes of sound and of the answer are
bounded, and no key, sound, word or text reaches a log, an error or a `Debug` form.

<!-- sketch -->
```rust
use shruti_hear::{AnswerPaths, Body, Field, HttpJsonRecogniser, HttpJsonSettings, Secret, Sent};

let mut answer = AnswerPaths::new("text");
answer.words = Some("words".to_owned());
answer.word_type = Some("type".to_owned());          // only "word" pieces count
answer.word_type_spacing = Some("spacing".to_owned()); // pieces between spacings are one word
answer.word_logprob = Some("logprob".to_owned());     // confidence = exp(logprob)
answer.word_start = Some("start".to_owned());         // seconds
answer.word_end = Some("end".to_owned());
let settings = HttpJsonSettings::new("https://speech.example/v1/speech-to-text")?
    .with_body(Body::multipart("file"))?                // file name "audio.wav"
    .with_language(Sent::Form, "language_code")?
    .with_language_code("en", "eng")?                   // else the code without its region
    .with_key("x-api-key", "", Secret::new(key_from_the_host)?)?
    .with_field(Field::form("model_id", "model-name"))?
    .with_field(Field::form("temperature", "0"))?
    .with_language_field("en", Field::form("numbers_format", "digits"))?
    .with_word_list(Sent::Form, "keyterms")?            // one field per word
    .without_word_list_for("bn")
    .with_answer(answer)?;
let recogniser = HttpJsonRecogniser::new(settings)?;
```

| Setting | Choices |
|---|---|
| `with_body` | `Body::RawWav` (the default: the WAV is the whole body, `Content-Type: audio/wav`, every value goes in the query) or `Body::Multipart { file_field, file_name }` |
| `with_language(sent, name)` | the language as a query parameter (`Sent::Query`) or a form field (`Sent::Form`); left out: not sent. `with_language_code` maps a language to the provider's code |
| `with_key(header, prefix, secret)` | such as `"Authorization"` with `"Bearer "`, or `"x-api-key"` with `""` |
| `with_field`, `with_language_field` | fixed `Field::query(name, value)` or `Field::form(name, value)`, for every request or for one language |
| `with_word_list(sent, name)`, `without_word_list_for(language)`, `with_word_list_max(n)` | the word list as a field repeated once per word (at most `n`, 100 by default), switched off per language; left out: not sent |
| `with_answer(AnswerPaths)` | dot paths (`result.text`, `alternatives.0.text`) to the text, the words, a word's text, type, confidence (0 to 1) or log-probability, start and end (seconds), and the flags `provisional` and `silence` |
| `with_connect_timeout`, `with_answer_bytes_max`, `with_sound_bytes_max`, `allow_plain_http` | as for `HttpRecogniser` |

A form field set for a raw WAV body is refused when the recogniser is made (`HttpSetupError::BadField`).

What it makes of the answer:

- **The words must be the text's words.** Pieces of one word (such as `don` and `'t` between two
  spacings) are joined; other types (sound events) are skipped. When the words, after joining, are
  not the words of the text one by one, the whole word list (times and confidences) is dropped and
  the text is kept.
- **The phrase's confidence** is the lowest word confidence. A log-probability becomes `exp(logprob)`
  from a table of tenths with straight lines between them, in integers (off by less than 0.2 % of
  the value, below one permille); a log-probability above 0 counts as 0.
- **Empty text, or the silence flag, is silence**, not an error: the answer is heard with empty text,
  and the core ends the part as heard nothing (see the guide, "Silence, short words and provisional
  answers").
- **The provisional flag** marks the answer provisional: its words are shown "to confirm".
- **Any status but 200** is a failure as `HttpRecogniser` maps it (`Auth`, `Quota`, `Rejected`,
  `Unavailable`, `TimedOut`, `Broken`), so the core asks the next recogniser.

The server's config file sets one up with `kind = "http-json"` (see [server.md](server.md)).

A recogniser may also be given `shortest_ms` in the settings (`shortestMs` in JSON): a part shorter
than that is not sent to it. A short "no" is worth more than a wasted request, so a part no
recogniser takes is shown as not understood when the host heard a voice in it.

### Testing a recogniser of your own

Run `shruti_hear::contract::check` against it with a clip of speech; it and the scripted doubles of
`shruti_hear::fakes` come with the `contract` feature, so turn it on for your tests only:

```toml
[dev-dependencies]
shruti-hear = { version = "0.1", features = ["contract"] }
```

The tests of `HttpRecogniser` do so against a fake server started inside the test (`crates/shruti-hear/tests/http`).
