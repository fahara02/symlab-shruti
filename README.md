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

## Use it

A whole dictation on one screen: [`examples/first_dictation.rs`](crates/shruti-core/examples/first_dictation.rs).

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

GUARANTEES_TABLE

On top of the attack files, a simulator plays whole dictations from a seed: frames lost, doubled, swapped and late;
recognisers that fail, hang, answer twice, flood, or answer in a foreign script; placers that are wrong, fail or hang;
a person who edits, undoes and answers; crashes and rebuilds from the events. Every step of every run is checked:
words counted, order kept, the person's text untouched, doubt shown, memory within its limit, and the state rebuilt
from the events equal to the live one. SIMULATION_LINE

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
  sound is told the offset to send again from. Room for sound is reserved when a dictation starts; a frame allocates
  nothing.
- **Hearing.** Recognisers are asked in the order of the settings, each with a time budget, inside a budget for the
  part. An answer is checked before it counts: too long, too many words for its sound, control characters, or letters
  of a script the language does not allow, and the next recogniser is asked. A fallback's text is provisional.
- **Second hearing.** When set, each part is heard by two recognisers. Where they differ in a decisive word (sides,
  negations, numbers: a setting per language) the phrase is marked disputed and the person is asked.
- **Order.** Phrases are committed in the order spoken, whatever order the answers come in. A part that never arrives
  is reported with the samples around it.
- **Placement.** A placer proposes items made of spans of heard words. It cannot give text: the core builds it. A
  proposal that doubles or overlaps a word, points outside what was heard, or touches the person's text is refused as
  a whole; words it leaves out are "not placed", and counted.
- **The person's text.** An item the person edited is theirs. Undo takes a phrase out and leaves the person's items
  alone. A placement prepared before the person's last change is refused as stale.
- **Crash.** The events alone rebuild the state that matters. They hold no sound. After a rebuild the client sends
  again the sound of every part not committed; wish ids carry the rebuild's number, so an answer to an old wish is
  never taken for a new one.

## How fast is it?

Measured with `cargo test --release -p shruti-core --test measure -- --ignored --nocapture`, on a server with an AMD
EPYC 9355P (4 cores given to the container, 3 GB), Rust 1.100.1, Linux. One run; the numbers vary with load.

MEASUREMENTS_TABLE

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

## What comes next

`shruti-core` is the first crate. Then: `shruti-place` (layouts, rules for changes of form such as "eighteen" to 18,
spoken corrections), `shruti-hear` (recogniser interface, cloud recognisers), `shruti-native` (local models in a
supervised worker process), `shruti-server` (gRPC and WebSocket, journal, resume) and a demo page. See
[DESIGN.md](DESIGN.md), [KNOWN_ISSUES.md](KNOWN_ISSUES.md) and [docs/failure-modes.md](docs/failure-modes.md).

## Develop

`cargo xtask check` runs everything CI runs: format, clippy with the size and safety limits, every test, and the
source rules (file size, layers, recursion, deviations, the requirement trace). See [CONTRIBUTING.md](CONTRIBUTING.md).

MIT licence.
