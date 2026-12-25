# Placers

A placer proposes where the heard words of a dictation belong. It never writes a word: a proposal is
spans of heard words, and the core checks it as a whole before anything is shown (guarantees 7 to
9). A placer is anything that implements `shruti_hear::Place`; the driver asks it whenever the core
wishes a placement. Shruti ships two kinds:

- **By rules, no model**: `shruti_place::RulePlacer` (behind `Place` as `shruti_hear::RulePlace`).
  Spoken headings, the terms of each field and the cursor. Nothing leaves the computer. A web page has the same
  rules in `@fhr-den/symlab-shruti`: `dictation.placeByRules(wish, description)` gives the crate's answer, byte for
  byte ([JavaScript](javascript.md#placing-by-rules)).
- **By a language model**: `shruti_place_ai::AiPlacer`, below. It asks a model where the words go,
  and turns the answer into a proposal the core checks.

Not certified, not a medical device, no claim of compliance with any standard.

## Heard text leaves the computer

An AI placer on a provider sends the dictation's words to that provider in every request: that is
how the model reads them. Use one only where the host's text may go to that provider, under the
host's own agreement with it ([DESIGN.md](../DESIGN.md): what a provider outside keeps is decided by
that provider and the host's contract with it). A model server on this computer or on the host's
own network keeps the text there. The library reads no key and no setting from the environment:
the host passes keys in, and their `Debug` form is redacted.

## How the model is asked

The model can only choose words, never write them.

1. The placer reads the words it may place: `shruti_place::free_words`, which reads the board in
   spoken order (`Board::reading()`) and leaves out the person's own words. Nothing to place: nothing
   is asked.
2. It writes a question: the fields in page order with their other names, terms and whether they
   have rows (from the checked `shruti_place::Description`), the cursor, and the heard words
   numbered one per line, a word held by an open question marked `(in question)`. When the core
   asks again after refusing a placement, the question says so.
3. It asks for **structured output**: one JSON object, one key for every field, each a list of
   `{"from", "to", "text", "row", "unsure"}`. `from` and `to` are the numbers of the first and the
   last heard word the value takes, **both included** (`from` equals `to` for one word); `text`
   is those words copied, as a check. The JSON schema lists every field as required and allows no
   other key, and goes to the provider's structured-output feature. (It carries no `minimum` on
   the numbers, which not every provider takes; they are checked on reading.)
4. It reads the answer strictly. Anything that is not exactly that object (not JSON, a fence around
   it, a missing or unknown key, a wrong type, a negative or fractional number, a row the field
   cannot have, more values than heard words) is a broken answer, and nothing of it is used.
5. The proposal's spans are built **from the numbers alone**: the text is never looked up in the
   heard words (`shruti_place::anchor` is not used for model answers). **A value is dropped and
   counted** when:
   - its numbers are out of range (below 1, above the last word) or backwards;
   - it takes a word an earlier value took, or a word an open question holds (the person's own
     words are never numbered);
   - its `text` is not the heard words it names, word for word and each word byte for byte
     apart from case; the spaces between words do not count. A heard `-5` copied as `5`, a heard
     `No.` copied as `no`, a model that "corrects" `left` to `right`: all dropped, never written.

   A value the model was unsure of is proposed to confirm. Words no value took are shown as not
   placed.
6. The proposal goes to the core, which checks it as for any placer.

`AiPlacer::report()` says how many values the model gave, how many were dropped, and why the last
placement failed; `dropped_total()` counts the dropped values since the placer was made.

## Failures

Every failure is an `AiFailure`, which names no word and no key:

| Failure | When | The core counts it as |
|---|---|---|
| `Refused` | the provider refused the request (4xx), or the model refused to answer | `WishFailed::Refused` |
| `Unavailable` | no connection, a key or address not taken, 429, 529, 5xx | `WishFailed::Unavailable` |
| `TimedOut` | the budget ran out before a whole answer | `WishFailed::Error` |
| `Broken` | not JSON, not the schema, cut short, or longer than the bounded read | `WishFailed::Error` |
| `Error` | anything else | `WishFailed::Error` |

The core then asks again or leaves the words not placed. With `Fallback`, the rules place them at
once instead.

## The budget

`AiPlacer::with_budget` sets the time one placement may take, connecting, sending and reading
included: a hard deadline (default 10 s, `AI_BUDGET_DEFAULT_MS`). Keep it below the dictation's
`place_budget_ms` (default 12 s), so the placer gives up before the core gives up the wish. The
answer is read up to `ModelSettings::with_answer_bytes_max` (default 256 KiB); a longer one is
broken.

Every setting is checked when it is set: `with_connect_timeout` (1 ms to
`CONNECT_TIMEOUT_MAX_MS`, a minute), `with_answer_bytes_max` (1 to `ANSWER_BYTES_MAX`, 16 MiB)
and `with_max_tokens` (1 to `MAX_TOKENS_MAX`) return `Err(SetupError::BadLimit)` for 0 or more
than the most.

## Claude (feature `anthropic`)

```toml
shruti-place-ai = { version = "0.1", features = ["anthropic"] }
```

<!-- sketch -->
```rust
use shruti_core::DurationMs;
use shruti_place_ai::{AiPlacer, AnthropicModel, Secret};

// The host reads the key from wherever it keeps secrets.
let key = Secret::new(key_from_the_host)?;
let model = AnthropicModel::new(AnthropicModel::settings(key)?)?.with_effort(Some("low"));
let placer = AiPlacer::new(description, model).with_budget(DurationMs(10_000));
```

It sends `POST https://api.anthropic.com/v1/messages` with `anthropic-version: 2026-10-21`, the
key in `x-api-key`, the system instructions in `system`, the question as the user message, and the
schema in `output_config.format` (`{"type": "json_schema", "schema": …}`). No sampling parameter
is sent (that API version refuses them). The default model is `claude-opus-5-6`
(`ANTHROPIC_MODEL_DEFAULT`), the model Anthropic's model overview recommends to start with; another
model is set with `ModelSettings::new(ANTHROPIC_ADDRESS, ANTHROPIC_PATH, "claude-haiku-5-5")`, for
example a faster one. `max_tokens` defaults to 16 000 because thinking counts toward it;
`with_effort` sets `output_config.effort` (such as `low`, for speed). Only an answer with
`stop_reason` `end_turn` is read: `refusal` is `Refused`, `max_tokens` or any other stop is
`Broken`.

## OpenAI-compatible servers (feature `openai`)

```toml
shruti-place-ai = { version = "0.1", features = ["openai"] }
```

<!-- sketch -->
```rust
use shruti_place_ai::{AiPlacer, AnswerFormat, CHAT_COMPLETIONS_PATH, ModelSettings, OpenAiModel};

// A server on this computer (vLLM, llama.cpp's server, Ollama and others):
let settings = ModelSettings::new("http://127.0.0.1:8000", CHAT_COMPLETIONS_PATH, "my-model")?;
let model = OpenAiModel::new(settings)?;
// A hosted one needs its key: `.with_key(Secret::new(key_from_the_host)?)`.
let placer = AiPlacer::new(description, model);
```

It sends `POST {address}/v1/chat/completions` with a system and a user message and
`response_format: {"type": "json_schema", "json_schema": {"name": "placement", "strict": true,
"schema": …}}`. A server without structured output can be asked for JSON mode with
`.with_format(AnswerFormat::JsonObject)`: the schema then goes in the system prompt, and the answer
is still checked against it here. A server that serves the interface under another path takes
`ModelSettings::with_path(…)`. Only an answer with `finish_reason` `stop` is read; a
`refusal` or `content_filter` is `Refused`, `length` is `Broken`.

Plain `http://` goes to this computer only (the name `localhost`, or a loopback address such as
`127.0.0.1` or `[::1]`; a name that only starts like one, such as `127.host.example`, is another
computer), unless `ModelSettings::allow_plain_http(true)` allows a server on the local network;
the words then cross that network unencrypted.

## Falling back to rules

<!-- sketch -->
```rust
use shruti_hear::{Place, RulePlace};
use shruti_place::RulePlacer;
use shruti_place_ai::{AiPlacer, Fallback};

let ai = AiPlacer::new(description.clone(), model);
let rules = RulePlace::new(RulePlacer::new(description));
let place: Box<dyn Place + Send> = Box::new(Fallback::new(ai, rules));
// world.place = Some(place);
```

`Fallback` asks the first placer and, when it fails, the second; `fell_back()` counts how often.
The driver gives a placer the time the core still gives the wish (`left`): the AI placer asks its
model for no longer than that or its own budget, whichever is shorter, and `Fallback` gives the
second placer what is left after the first.

## Another provider

Implement `shruti_place_ai::Model`: send the `ModelQuestion` (`system()`, `user()`, `schema()`) and return
the model's answer text by the deadline, without logging either. The placer does the rest: the
strict reading, building spans from the word numbers, the text check and the counting.
