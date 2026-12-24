<h1 align="center">Symlab Shruti</h1>

<p align="center"><strong>Speech in, text in the right field out, with every sample and every word accounted for.</strong></p>

<p align="center">
  <img src="https://img.shields.io/badge/status-0.1%20pre--release-16100f" alt="Pre-release" />
  <img src="https://img.shields.io/badge/dependencies-0-16100f" alt="No dependencies" />
  <img src="https://img.shields.io/badge/unsafe-forbidden-16100f" alt="No unsafe code" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-16100f" alt="MIT license" /></a>
</p>

Shruti (শ্রুতি) means what is heard. It sits beside [Ison](https://github.com/fahara02/symlab-ison), which captures
the sound, and [Kalam](https://github.com/fahara02/symlab-kalam), which writes the page.

A person speaks; the words should stand in the right field of a form, quickly, and the person should be able to trust
them. A wrong side, a lost "not" or a changed number does more harm than a late word. Shruti is a speech engine built
around that order: **right before fast, nothing lost, honest about doubt.** It knows no trade, form or product. A host
gives it sound and a layout of fields; it returns words and where they belong.

This repository holds the first part, **`shruti-core`**: the whole dictation as a pure state machine. Commands come
in, each with its moment; numbered events and wishes come out (hear this part, read the live words, place the words).
The core has no clock, thread, network, file or dependency, so the same commands give the same bytes on every system,
and a whole dictation with every fault can be replayed from a seed.

## Why use it

Calling a speech recogniser is easy. Building dictation people can rely on is not. The trouble starts after the
recogniser answers:

- **Words get lost quietly.** A dropped connection, a frame that arrives late, a phrase recognised out of order, a
  placement that leaves a word out: each loses words without an error anywhere.
- **The meaning flips.** A model that tidies text turns "left" into "right", drops a "not", or rounds a number. A
  recogniser in noise writes a sentence nobody said, or repeats itself.
- **The person's work is undone.** A late answer overwrites a field the person has just corrected.
- **One fault stops everything.** A native model that crashes takes the server down with it; a cloud recogniser that
  hangs blocks the next phrase.

Shruti is the layer that deals with all of this, the same way every time, so a product team does not have to find
these failures one incident at a time. It keeps the words, the order and the person's text; it shows doubt instead
of hiding it; it never writes a word of its own; it survives crashes and replays them exactly. Every one of those
promises is a test that tries to break it.

**Use it when** people dictate into structured forms and a wrong word costs something, for example:

| Who | What they dictate | Why Shruti fits |
|---|---|---|
| Field inspectors and surveyors | Inspection reports with sides, measures and defects | "left", "no" and "12 mm" are decisive words: a disagreement between two recognisers becomes a question, never a guess |
| Maintenance and repair crews | Work orders and checklists, hands busy | Phrases land in the right fields; words that fit nowhere are shown as "not placed", never dropped |
| Warehouse, logistics, order entry | Item rows with counts and units | Fields that repeat in rows; "twenty five millimetres" written as "25 mm" by a named rule, linked to what was said |
| Teams that take notes and minutes | Meeting notes, decisions, action items | Spoken headings send words to sections; the person's own edits are never overwritten |
| Accessibility and hands-free work | Any form, by voice | Live words settle without flicker; every word can be traced back to the sound it came from |
| Products that must work offline or on site | Any of the above, without the cloud | Local models through ONNX Runtime and C++ runtimes, in a supervised process; the browser package runs locally too |

It suits products that need evidence as well as features: every requirement is numbered and traced to a test, and a
whole dictation can be replayed from its events. It does not make a product certified; regulated uses need their own assessment.

**Look elsewhere when** you need captions or subtitles, a voice assistant or chatbot (voice-agent frameworks fit
better), one-off transcription of a recording, or speaker separation: Shruti does none of these.

## Use it

A whole dictation, with a recogniser and a placer played by a few lines: [`examples/first_dictation.rs`](crates/shruti-core/examples/first_dictation.rs).

```rust
let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
let frame = Frame { part: PartNo(0), part_start: SampleOffset(0), offset: Samples(0), pcm };
dictation.step(TimeMs(1_000), &Command::Sound(frame));
let step = dictation.step(TimeMs(1_000), &Command::Cut { part: PartNo(0), part_start: SampleOffset(0), length });
for wish in step.wishes {
    // Wish::Hear: give the sound to a recogniser, answer with Command::Result.
    // Wish::Place: propose where the words go, as spans of heard words, never as text.
}
```

`Settings::check` turns a `SettingsDraft` into `Settings` and reports every problem at once; a dictation can only
start from checked settings. Every step answers the command (`Taken`, `AlreadyHad`, `Ignored`, `Refused`) and lists
what the world did wrong on the way, without stopping.

## What it promises

Thirteen guarantees: the six of every Symlab library, and seven more for speech. Each has its own attack file in
[`crates/shruti-core/tests/guarantees`](crates/shruti-core/tests/guarantees) and is listed here because that file
passes.

| # | Guarantee | What it means | Attack file |
|---|---|---|---|
| 1 | **Nothing throws** | No command, answer, moment or setting can crash the engine; every failure is a typed answer. | [`nothing_throws.rs`](crates/shruti-core/tests/guarantees/nothing_throws.rs): a fuzzer over every kind of command and answer |
| 2 | **Always keeps working** | After any fault the next part is heard normally. Every recogniser in the order gets time of its own; nothing waits for ever. | [`keeps_working.rs`](crates/shruti-core/tests/guarantees/keeps_working.rs) |
| 3 | **Action faults don't halt** | A failing recogniser, placer or reader of live words is listed in the step's failures; the step completes, phrases still come. | [`action_faults_dont_halt.rs`](crates/shruti-core/tests/guarantees/action_faults_dont_halt.rs) |
| 4 | **Atomic** | A phrase comes with its questions in one step; a placement changes all its items or none; a step that breaks a rule commits nothing. | [`atomic.rs`](crates/shruti-core/tests/guarantees/atomic.rs) |
| 5 | **Idempotent** | A frame, cut, answer or stop sent twice counts once; a committed part is never heard again, also after a crash. | [`idempotent.rs`](crates/shruti-core/tests/guarantees/idempotent.rs) |
| 6 | **One step at a time** | Phrases come in the order spoken, whatever order the answers come in; a gap is reported at its exact samples. | [`one_step_at_a_time.rs`](crates/shruti-core/tests/guarantees/one_step_at_a_time.rs) |
| 7 | **Every word is accounted for** | Each heard word is in a field, not placed, in a question, the person's, withdrawn or replaced: exactly one. | [`every_word_accounted.rs`](crates/shruti-core/tests/guarantees/every_word_accounted.rs) |
| 8 | **No word of its own** | Placed text is what was heard: a placer gives spans, the core builds the text. | [`no_word_of_its_own.rs`](crates/shruti-core/tests/guarantees/no_word_of_its_own.rs) |
| 9 | **The user's text is the user's** | What the person changed is never changed, moved or removed by the engine; an outdated placement is refused. | [`users_text.rs`](crates/shruti-core/tests/guarantees/users_text.rs) |
| 10 | **Doubt is shown** | Fallback, low-confidence, unchecked and disputed text is never shown as settled; a decisive disagreement becomes a question. | [`doubt_is_shown.rs`](crates/shruti-core/tests/guarantees/doubt_is_shown.rs) |
| 11 | **Bounded** | Sound held, parts, events, items, questions and every wait have a limit; reaching one is a typed answer; a frame allocates nothing when no live words are read. | [`bounded.rs`](crates/shruti-core/tests/guarantees/bounded.rs) |
| 12 | **Leaves nothing behind** | Sound is released once heard; heard words and sound never appear in `Debug` or errors. | [`leaves_nothing_behind.rs`](crates/shruti-core/tests/guarantees/leaves_nothing_behind.rs) |
| 13 | **Same in, same out** | The same commands, moments and answers give the same bytes; the events alone rebuild the state. | [`same_in_same_out.rs`](crates/shruti-core/tests/guarantees/same_in_same_out.rs) |

For each guarantee the core was also broken once on purpose, to show that its file notices:
[docs/deliberate-breaks.md](docs/deliberate-breaks.md). Requirements are numbered in
[docs/requirements.md](docs/requirements.md), and `cargo xtask trace` maps each one to its tests.

On top of the attack files, a simulator plays whole dictations from a seed: frames lost, doubled, swapped and late;
recognisers that fail, hang, answer twice, flood, or answer in a foreign script; placers that are wrong, fail or hang;
a person who edits, undoes and answers; crashes and rebuilds from the events. Every step of every run is checked:
words counted, order kept, the person's text untouched, doubt shown, memory within its limit, and the state rebuilt
from the events equal to the live one. Before release, one million seeded dictations ran this way: 3,501,945 parts, 2,060,900 phrases and
100,019,926 checked steps, with no broken check (561 s in a release build). A failing seed prints itself
and runs again alone with `SHRUTI_SEED`.

## How it works

```
 sound ─► door ─► ordered parts ─► recognisers ─► commit ─► placer ─► events
          offsets  numbered by       budget, order,   atomic    spans     numbered,
          checked  the client        fallback,                checked   replayable
                                     second hearing
            └► live words (only what two readings agree on stands still)
```

- **The door.** Every frame names its part, the part's first sample and its own offset. Frames may come in any
  order; they fill their holes. Sound that never arrived is reported at its exact samples. A client that keeps its
  sound is told the offset to send again from. Room for sound is reserved when a dictation starts and holds a part
  until it is heard; a frame allocates nothing, except the copy of sound a reading of live words takes. The copy each
  recogniser receives is never more than the sound held, so a dictation holds at most twice its sound limit.
- **Hearing.** Recognisers are asked in the order of the settings, each with a time budget of its own: a part is given
  up only after each one was asked, so a slow recogniser never uses up the next one's time. The part budget only
  bounds the wait for a better or second answer. An answer is checked before it counts: too long, too many words for its sound, control characters, or letters
  of a script the language does not allow, and the next recogniser is asked. A fallback's text is provisional.
- **Second hearing.** When set, each part is heard by two recognisers. Where they differ in a decisive word (sides,
  negations, numbers: a setting per language) the phrase is marked disputed and the person is asked. Words a language
  lists as equivalent ("18" and "eighteen") raise nothing. An item that holds, stands beside or jumps over disputed
  words names the question and stays "to confirm" until it is answered; the answer keeps its place in the phrase.
- **Order.** Phrases are committed in the order spoken, whatever order the answers come in. A part that never arrives
  is reported with the samples around it.
- **Placement.** A placer proposes items made of spans of heard words. It cannot give text: the core builds it. A
  proposal that doubles or overlaps a word, points outside what was heard, touches the person's text, or separates a
  decisive word from the word after it ("no" from "water", "12" from "mm") is refused as a whole; words it leaves out are "not placed", and counted.
- **The person's text.** An item the person edited is theirs. Undo takes a phrase out and leaves the person's items
  alone. A placement prepared before the person's last change is refused as stale.
- **Crash.** The events alone rebuild the state that matters. They hold no sound. After a rebuild the client sends
  again the sound of every part not committed; wish ids carry the rebuild's number, so an answer to an old wish is
  never taken for a new one.

## How fast is it?

Measured with `cargo test --release -p shruti-core --test measure -- --ignored --nocapture`, on a server with an AMD
EPYC (the container limited to 4 CPUs and 3 GB, the machine shared with another build at the time), Rust 1.100.1,
Linux. One run; the numbers vary with load, the maxima most.

| What | Result |
|---|---|
| One sound frame (1600 samples, 100 ms) | p50 0.30 µs, p99 0.80 µs |
| One cut (a part of 2 s; the hearing wish is made) | p50 4.8 µs, p99 85 µs |
| One tick | p50 0.25 µs, p99 1.3 µs |
| Checking a placement | 0.5 to 0.75 ms per 1000 words; 139 ms for the largest dictation (200,000 words) |
| Memory of one dictation | 1.98 MB, reserved at start; 3.42 MB with 60 s of sound waiting to be heard |
| The simulator | about 1,300 whole dictations, 134,000 checked steps a second, on one CPU |

## What the guarantees do not check

The thirteen guarantees are about what the engine does with what it hears. They are not a check of what was heard.

- **A recogniser's own mistakes.** If a recogniser writes a "no" that was never spoken, or leaves one out, and no
  second hearing differs, the phrase is written as heard and the engine raises nothing. With one recogniser in noise we
  have seen exactly that. A second hearing from a different engine catches some such mistakes; nothing catches a
  mistake every hearing makes alike.
- **Which words matter.** Sides, negations and numbers are decisive only because the settings list them per language.
  A word missing from the list is compared like any other.
- **What a field means.** A field declared to hold a decisive word alone (a side, a number with its unit on the form,
  a yes or no) may take "no" apart from the word it negates. The engine cannot tell a negation from a side; only the
  host knows that the field is the yes or no for that very thing.
- **Where a placer puts words.** The engine checks that a placement uses heard words, keeps each word once, leaves
  the person's text alone and keeps decisive words whole. It cannot know whether "left" belongs in this field or that
  one.
- **The host's side.** Showing questions, doubt and words not placed is the host's job; the engine only makes sure
  they are there, in the board and in the events.

## Limits, stated openly

- No engine can promise that recognition is right. Shruti makes known doubt visible; it cannot find a mistake on which
  every recogniser agrees with confidence.
- What a cloud recogniser keeps is decided by that provider and the host's contract with it.
- After a crash, a cloud request that left before its answer was written down may be made and billed again. The text
  still counts once.
- Releasing memory is not proof that no trace of it remains in the computer's memory.

## What it will not do

Record or archive sound, tell speakers apart, translate, summarise, write text for the person, or act on voice
commands for the rest of an application.

## The parts

| Part | What it does |
|---|---|
| `shruti-core` | The dictation as a pure state machine: the door, ordered commit, recogniser order, word accounting, owners, questions, rules of form |
| `shruti-place` | Proposes placements: spoken headings, terms, the cursor; anchors a model's values to heard words |
| `shruti-hear` | What a recogniser is, a contract suite any implementation can run, and a driver that does a dictation's wishes |
| `shruti-native` | The bridge to native runtimes (sherpa-onnx on ONNX Runtime, whisper.cpp, ONNX Runtime itself) in a supervised worker process: a crash in C++ comes back as a result |
| `@fhr-den/symlab-shruti` | The core in the browser, as WebAssembly, next to Ison |

Still to come: a server (gRPC and WebSocket, journal, resume) and more rules of form. See [DESIGN.md](DESIGN.md),
[KNOWN_ISSUES.md](KNOWN_ISSUES.md) and [docs/failure-modes.md](docs/failure-modes.md).

## Learn it

- [Tutorial](docs/tutorial.md): your first dictation, placing with rules, the browser, local models.
- [Guide](docs/guide.md): every idea, the guarantees in plain words, every setting with its default and range,
  rebuilding after a crash, showing doubt.
- [FAQ and support](docs/faq.md).

The same pages are on the site: https://fahara02.github.io/symlab-shruti/docs/

Shruti is not certified and is not a medical device. It makes no claim of compliance with any standard.

## Develop

`cargo xtask check` runs everything CI runs: format, clippy with the size and safety limits, every test, and the
source rules (file size, layers, recursion, deviations, the requirement trace). See [CONTRIBUTING.md](CONTRIBUTING.md).

MIT licence.
