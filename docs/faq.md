# FAQ

Short answers, with a link to the long one.

## Using it

### Does Shruti recognise speech by itself?

No. `shruti-core` decides which sound to hear, when, by whom, and what to do with the answer. The hearing is done by
recognisers the host provides: a cloud service, or a local model. `shruti-native` will run local models in a worker
process of their own; see [lesson 4 of the tutorial](tutorial.md#4-local-models).

### Why does it never wait, and why do I send the time?

The core has no clock and no threads, so the same commands always give the same result, and a crash can be rebuilt
from the events. You send the moment with every command, and a `Command::Tick` at `step.next_deadline`. If you never
tick, a recogniser that hangs is given up only at your next command.

### What happens when a recogniser fails or hangs?

The next recogniser in the order is asked. Each has its own time budget (`answer_budget_ms`), so a slow one never uses
up the next one's time. When every recogniser has failed, the part is reported as `EventKind::NotHeard` and the
dictation goes on with the next part. Details: [failure-modes.md](failure-modes.md#recognisers).

### Can a placer or a language model write words that were not said?

No. A placer gives spans of heard words; the engine builds the text. A model's values go through
`shruti_place::anchor`, which finds them in the heard words or drops them. See guarantee 8 in the
[guide](guide.md#the-thirteen-guarantees).

### Why was my placement refused?

A placement is checked as a whole and refused as a whole. The step's failures say why:
`Failure::PlacementRefused { why }`. Common reasons: a field the layout does not have (`UnknownField`), a word in two
items (`WordTwice`), a decisive word cut off from the word after it (`SplitsDecisive`), words of the person's
(`PersonsWords`), or a placement prepared before the person's last change (`Stale`). The engine asks once more and
tells the placer why in `PlaceWish::refused`. If that one is refused too, the words are shown as not placed.

### What is a decisive word, and which are mine?

A word whose change alters the meaning: a side, a negation, a number, a unit. You list them per language in
`LanguageDraft::decisive`; every word with a digit counts too, unless you turn off `digits_are_decisive`. A word not
on the list is compared like any other, so the list is yours to get right.

### Do I need two recognisers?

No, one is enough to run. A second hearing (`second_hearing: true`) asks the next recogniser too and turns a
disagreement in a decisive word into a question. It catches some mistakes that one recogniser cannot catch by itself;
nothing catches a mistake every recogniser makes alike.

### Can I turn placement off?

Yes: `placement: false`. Phrases are still written, and their events hold every word. This is the way to start when
you only want text.

### What happens to the sound?

It is held only until its part is heard (twice, with a second hearing), then released. It is never in an event, so
never in a journal. A finished dictation holds no sound. Live words take a copy of the sound so far while they are
read.

### Where are the words kept?

In the events, in memory, inside the `Dictation`. Where you write them, for how long, and who may read them is your
decision. Heard words never appear in the `Debug` form of steps, errors or settings problems.

### How do I rebuild after a crash?

Keep every event, then call `Dictation::rebuild(events, now)`. See
[the guide](guide.md#rebuild-after-a-crash).

### Can I use it in a browser?

Yes, through the npm package `@fhr-den/symlab-shruti`, which is the same engine in WebAssembly. See
[lesson 3](tutorial.md#3-in-the-browser).

### Is Shruti certified for any use?

No. It is not certified, it is not a medical device, and it makes no claim of compliance with any standard. It makes
known doubt visible; it cannot promise that recognition is right.

## Versions and platforms

| | Supported |
|---|---|
| Shruti | 0.1.x, pre-release. The public API may change between minor versions until 1.0 |
| Rust | 1.85 or newer, edition 2024. CI builds with the latest stable Rust |
| Operating systems | `shruti-core` and `shruti-place` use only the standard library and run wherever Rust's `std` does. CI checks Linux and Windows on every push |
| WebAssembly | `wasm32-unknown-unknown`, for the npm package |
| Node | 22 or newer for the npm package `@fhr-den/symlab-shruti` (its `engines` field). The documentation build needs Node 18 or newer |
| Browsers | Browsers with WebAssembly. Capturing sound with Ison also needs `AudioWorklet`; see Ison's own page |
| Local models | To fill from [native.md](native.md): platforms and runtimes of `shruti-native` |

## Support

### Report a problem

Open an issue at [github.com/fahara02/symlab-shruti/issues](https://github.com/fahara02/symlab-shruti/issues). Please
include:

- the version, your operating system, and your Rust or Node version;
- the settings, and the commands, moments and answers that lead to the problem, or a simulator seed
  (`SHRUTI_SEED=1234` runs one seed alone);
- what you expected, and what happened: the step's `answer` and `failures`, or the `InternalFault` rule.

Do not send real recordings or real dictated text. Made-up words show a problem just as well.

An `Answer::Fault(InternalFault { rule })` is always a bug of ours. The dictation stops taking commands; the text so far
is in its events. Report the rule's name.

### Report a security problem

Do not open a public issue. Report it privately through
[GitHub Security Advisories](https://github.com/fahara02/symlab-shruti/security/advisories/new), as
[SECURITY.md](../SECURITY.md) explains. That includes anything that crashes the engine, makes a dictation never end,
passes a memory limit, or shows heard text or sound where it should not be.

### Known issues

Known limits of each version, with a way around, are in [KNOWN_ISSUES.md](../KNOWN_ISSUES.md). Changes are in
[CHANGELOG.md](../CHANGELOG.md).

### Contribute

[CONTRIBUTING.md](../CONTRIBUTING.md) has the code standard and the one command that checks everything:
`cargo xtask check`.
