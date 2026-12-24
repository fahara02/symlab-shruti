# Tutorial

Four short lessons. The first two take an hour together and need only Rust. The third puts Shruti in a web page. The
fourth hears real speech with local models.

1. [Your first dictation](#1-your-first-dictation): settings, sound, a cut, a hearing, a placement, the end.
2. [Placing with rules](#2-placing-with-rules): describe your fields, and let `RulePlacer` choose where words go.
3. [In the browser](#3-in-the-browser): the npm package, with sound from Ison.
4. [Local models](#4-local-models): a recogniser on your own machine.

You need Rust 1.85 or newer. Words in `code` are names from the crates; the [guide](guide.md) explains each idea once.

## 1. Your first dictation

A dictation is a conversation between your program (the **host**) and the engine. You send **commands**, each with the
moment it happened. Every command returns a **step**: what it caused. A step can hold **wishes**: work the engine needs
done outside, such as "hear this part". You do the work and send the answer back as another command.

The engine never waits, never reads a clock, never touches a file or the network. So the whole lesson runs in one
function, with no threads.

The program is [`crates/shruti-core/examples/first_dictation.rs`](../crates/shruti-core/examples/first_dictation.rs).
Run it from a clone of the repository:

```sh
cargo run -p shruti-core --example first_dictation
```

It prints:

<!-- output: shruti-core/first_dictation -->
```text
Field { field: FieldId("notes"), row: 0 } holds "no water seen"
finished: true
```

Here is how it gets there, in six steps.

### Step 1: settings

A dictation starts only from checked settings. You write a `SettingsDraft`; `Settings::check` turns it into
`Settings`, or returns every problem at once.

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
/// English, one recogniser, one field.
fn settings() -> Result<Settings, Failed> {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("my recogniser")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}
```

- `language` is the language the dictation starts in. It must be one of `languages`.
- `LanguageDraft::new("en", &[Script::Latin])` says that answers in English are written in Latin letters. An answer in
  another script is refused.
- `RecogniserDraft::new("my recogniser")` names one recogniser. The name means something only to you; the engine
  knows it by its place in the list.
- The layout has one field, `notes`.
- `live_words: false` turns off the words shown while a person still speaks. They are on by default.

Everything else keeps its default. The [settings reference](guide.md#settings-reference) lists every limit.

### Step 2: frames

Sound comes in **parts**, numbered by you from 0. A part is a stretch of speech, usually ended by a pause. Each
**frame** of sound names its part, the part's first sample on the dictation's clock (`part_start`) and its own
`offset` in the part. That is how the engine notices sound that was lost, doubled or swapped.

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
/// Sends one second of sound as part 0 and cuts it; returns the wishes that follow.
fn speak(dictation: &mut Dictation) -> Result<Vec<Wish>, Failed> {
    let (part, part_start) = (PartNo(0), SampleOffset(0));
    let pcm = vec![1; 16_000];
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm,
    };
    let taken = dictation.step(TimeMs(1_000), &Command::Sound(frame)).answer;
    if taken != Answer::Taken {
        return Err(format!("frame not taken: {taken:?}").into());
    }
```

The sound is mono, 16-bit, at the dictation's sample rate (16 kHz unless you set another). Here it is one second of
silence-like samples, in a single frame. A real host sends small frames, for example 20 ms each, with `offset` going
up by the samples sent.

Every step has an `answer`: `Taken`, `AlreadyHad` (you sent it before; it counts once), `Ignored` or `Refused` with a
reason. A refused command changes nothing, so you may send it again.

### Step 3: the cut

A **cut** says the part is complete, and how long it is. Now the engine can hear it.

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(16_000),
        voiced: true,
    };
    Ok(dictation.step(TimeMs(1_000), &cut).wishes)
}
```

The step that takes the cut holds a wish: `Wish::Hear`. It carries the part's sound, its language, the language's word
list, and `until`: the moment after which the engine stops waiting and asks the next recogniser.

### Step 4: hear the wish

The host does the work. In this lesson, `world` plays both your recogniser and your placer. The recogniser "hears"
three words:

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
/// The host's side: a recogniser that hears three words, a placer that puts them in "notes".
fn world(wish: Wish) -> Option<(WishId, WishAnswer)> {
    match wish {
        Wish::Hear(hear) => {
            let text = Spoken::new("no water seen".to_owned());
            Some((
                hear.id,
                WishAnswer::Heard {
                    text,
                    confidence: None,
                    provisional: false,
                },
            ))
        }
```

The answer goes back as `Command::Result { wish, answer }`. The engine checks it before it counts: too long, too many
words for one second of sound, control characters, letters of another script, the same words looping, or nothing but a
phrase recognisers invent over silence, and it would be refused and the next recogniser asked. This one passes, and the part becomes a **phrase**: the event `EventKind::Phrase`.

`Spoken` is heard text. Its `Debug` form shows only its length, so heard words never land in a log by accident.

### Step 5: place the wish

A phrase makes the engine ask where its words go: `Wish::Place`. A **placer** answers with **items**. An item is a
place (a field, or "not placed") and **spans**: runs of heard words, by position. A placer cannot give text. The
engine builds the text from the spans, so no word can appear that was not heard.

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
        Wish::Place(place) => {
            let words = WordRange { start: 0, end: 3 };
            let spans = vec![Span {
                source: Source::Part(PartNo(0)),
                words,
            }];
            let field = Place::Field {
                field: FieldId("notes".to_owned()),
                row: 0,
            };
            let item = ProposedItem {
                keep: None,
                place: field,
                certainty: Certainty::Certain,
                spans,
            };
            Some((
                place.id,
                WishAnswer::Placed(Proposal {
                    forms: Vec::new(),
                    items: vec![item],
                }),
            ))
        }
        Wish::ReadLive(_) | Wish::Forget(_) => None,
    }
}
```

Words 0 to 3 (the end is not included) of part 0 go into `notes`. `forms` stays empty here: it is where a placer
names a rule of the engine that writes some heard words another way, such as "twelve" as "12" (see
[the guide](guide.md#changes-of-form)). The engine checks the whole proposal: every word
heard, each in one item only, nothing of the person's touched, no decisive word cut off from the word after it. If one
item is wrong, the whole proposal is refused and nothing changes. Here it passes: the event `EventKind::Placed`.

### Step 6: stop

The main loop sends each answer and collects the new wishes, then stops:

<!-- from: crates/shruti-core/examples/first_dictation.rs -->
```rust
fn main() -> Result<(), Failed> {
    let (mut dictation, _) = Dictation::start(settings()?, TimeMs(0));
    let mut wishes = speak(&mut dictation)?;
    let mut at: u64 = 1_000;
    while let Some(wish) = wishes.pop() {
        let Some((wish, answer)) = world(wish) else {
            continue;
        };
        at = at.saturating_add(300);
        wishes.extend(
            dictation
                .step(TimeMs(at), &Command::Result { wish, answer })
                .wishes,
        );
    }
    let stopped = dictation
        .step(
            TimeMs(at),
            &Command::Stop {
                next_part: PartNo(1),
            },
        )
        .answer;
    if stopped != Answer::Taken {
        return Err(format!("stop not taken: {stopped:?}").into());
    }
```

`Command::Stop { next_part: PartNo(1) }` says "I sent parts up to 0". The dictation finishes once every part before
`next_part` is done and no placement is under way. Then `dictation.board()` holds the result: the heard words, the
items and any open questions.

### What a real host adds

The lesson leaves out three things a real host must do:

- **Send `Command::Tick`.** The engine notices time only through commands. Every step says when it next needs one, in
  `step.next_deadline`. Send a tick then (or every 100 to 500 ms), or a recogniser that hangs is never given up.
- **Keep the events.** Every step's `events` are numbered from 1. They alone rebuild the dictation after a crash. See
  [the guide](guide.md#rebuild-after-a-crash).
- **Show what the engine shows.** Questions, doubt and words not placed must reach the person. See
  [the guide](guide.md#show-questions-and-doubt).

## 2. Placing with rules

Writing spans by hand is fine for one field. For a real form, the crate `shruti-place` proposes placements for you.
`RulePlacer` follows the way people dictate into a form:

1. If the cursor is set to "only here", everything goes there.
2. A sentence that is only a field's heading ("Defects.") makes that field the current one. The heading's own words
   are shown as not placed, since a heading is a command, not content.
3. While a heading is current, sentences go to its field.
4. Otherwise a sentence goes to the field whose **terms** it holds most often. A tie goes to the field first on the
   page.
5. Otherwise it goes to the cursor's field, marked to confirm. With no cursor it is not placed.

A sentence ends at `.`, `?`, `!`, `;` or `:`, and at the end of a part.

The program below is built and run with the documents (see [how the code is checked](#how-the-code-here-is-checked)).
Put it in `examples/placing_with_rules.rs` of a crate that depends on `shruti-core` and `shruti-place`, and run
`cargo run --example placing_with_rules`.

### The settings

An inspection report with two fields. Sides and negations are **decisive words**: the engine never lets a placer cut
"not" off from the word after it.

<!-- compile: placing_with_rules -->
```rust
//! Placing with rules: a described layout, three spoken parts, and `RulePlacer`.

use std::io::Write;

use shruti_core::{
    Answer, Command, Dictation, FieldDraft, Frame, LanguageDraft, LayoutDraft, PartNo, Place,
    RecogniserDraft, SampleOffset, Samples, Script, Settings, SettingsDraft, Spoken, TimeMs, Wish,
    WishAnswer,
};
use shruti_place::{Description, DescriptionDraft, FieldDescription, RulePlacer};

type Failed = Box<dyn std::error::Error>;

/// Samples in one second at the default rate of 16 kHz.
const SECOND: u64 = 16_000;

/// English with its decisive words, one recogniser, two fields.
fn settings() -> Result<Settings, Failed> {
    let mut english = LanguageDraft::new("en", &[Script::Latin]);
    english.decisive = ["left", "right", "no", "not"].map(str::to_owned).to_vec();
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![english],
        recognisers: vec![RecogniserDraft::new("my recogniser")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("defects"), FieldDraft::plain("action")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}
```

`LanguageDraft::new` already makes every word with a digit decisive (`digits_are_decisive`), so "12" stays with "mm".

### The description

The layout says which fields exist. The **description** says what they mean to a placer: the heading as written,
other names it is said by, and terms that point to it. `Description::check` checks it against the layout and returns
every problem at once.

<!-- compile: placing_with_rules -->
```rust
/// What the fields mean to the placer.
fn description(settings: &Settings) -> Result<Description, Failed> {
    let draft = DescriptionDraft {
        fields: vec![
            FieldDescription {
                id: "defects".to_owned(),
                title: "Defects".to_owned(),
                other_names: vec!["what we saw".to_owned()],
                terms: vec!["crack".to_owned(), "seal".to_owned()],
            },
            FieldDescription {
                id: "action".to_owned(),
                title: "Action".to_owned(),
                other_names: vec!["to do".to_owned()],
                terms: vec!["replace".to_owned(), "order".to_owned()],
            },
        ],
    };
    Description::check(&draft, settings).map_err(|problems| format!("{problems:?}").into())
}
```

A heading or term has at most `PHRASE_WORDS_MAX` (6) words. Headings and terms are compared in lower case, without
the punctuation around words.

### The host

One function speaks a part and answers every wish that follows. The recogniser is played by a fixed text. The placer
is `RulePlacer::propose`: it reads the whole dictation as it stands and proposes a placement for all of it.

<!-- compile: placing_with_rules -->
```rust
/// Speaks part `number` as one second of sound, hears it as `text`, and places with the rules.
fn speak(
    dictation: &mut Dictation,
    placer: &RulePlacer,
    number: u32,
    text: &str,
) -> Result<(), Failed> {
    let part = PartNo(number);
    let part_start = SampleOffset(u64::from(number).saturating_mul(SECOND));
    let at = TimeMs(u64::from(number).saturating_mul(1_000).saturating_add(1_000));
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm: vec![1; 16_000],
    };
    let taken = dictation.step(at, &Command::Sound(frame)).answer;
    if taken != Answer::Taken {
        return Err(format!("frame not taken: {taken:?}").into());
    }
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(SECOND),
    };
    let mut wishes = dictation.step(at, &cut).wishes;
    while let Some(wish) = wishes.pop() {
        let (wish, answer) = match wish {
            Wish::Hear(hear) => {
                let text = Spoken::new(text.to_owned());
                let heard = WishAnswer::Heard {
                    text,
                    confidence: None,
                };
                (hear.id, heard)
            }
            Wish::Place(place) => (place.id, WishAnswer::Placed(placer.propose(dictation))),
            Wish::ReadLive(_) | Wish::Forget(_) => continue,
        };
        let step = dictation.step(at, &Command::Result { wish, answer });
        wishes.extend(step.wishes);
    }
    Ok(())
}
```

Each new phrase asks for a new placement of the whole dictation. The placer proposes all of it again, and the engine
turns the difference into changes: items added, replaced or removed, in one `EventKind::Placed`.

### The run

Three parts: a sentence with a term, a heading, and a sentence under that heading.

<!-- compile: placing_with_rules -->
```rust
fn main() -> Result<(), Failed> {
    let settings = settings()?;
    let placer = RulePlacer::new(description(&settings)?);
    let (mut dictation, _) = Dictation::start(settings, TimeMs(0));
    let spoken = [
        "the left door seal is not tight.",
        "Action.",
        "order a new seal by Friday.",
    ];
    for (number, text) in (0_u32..).zip(spoken) {
        speak(&mut dictation, &placer, number, text)?;
    }
    let stop = Command::Stop {
        next_part: PartNo(3),
    };
    let _ = dictation.step(TimeMs(9_000), &stop);
    let mut out = std::io::stdout().lock();
    for item in dictation.board().items.iter() {
        let place = match &item.place {
            Place::Field { field, .. } => field.0.as_str(),
            Place::NotPlaced => "(not placed)",
        };
        writeln!(out, "{place:>12}: {}", item.text.as_str())?;
    }
    writeln!(out, "finished: {}", dictation.is_finished())?;
    Ok(())
}
```

It prints:

<!-- output: placing_with_rules -->
```text
    defects: the left door seal is not tight.
(not placed): Action.
      action: order a new seal by Friday.
finished: true
```

- "seal" is a term of `defects`, so the first sentence goes there (rule 4).
- "Action." is a heading: it makes `action` current and is itself shown as not placed (rule 2).
- The last sentence holds "seal" too, but a heading is current, so it goes to `action` (rule 3).

Every word is somewhere: in a field or shown as not placed. That is guarantee 7, and the engine checks it after every
step.

### A model instead of rules

When a language model chooses the fields, ask it to copy values word for word, then give its values to
`shruti_place::anchor(dictation.board(), &values)`. Each `Value` names a field, a row and the text. `anchor` finds
each value in the heard words and turns it into spans. A value that was never heard is dropped and counted in
`Anchored::dropped`, never written. Words no value took are shown as not placed. Send `anchored.proposal` as the
answer to the `Wish::Place`.

## 3. In the browser

The npm package `@fhr-den/symlab-shruti` is the same engine, compiled to WebAssembly, with no other runtime
dependency. Commands, steps, events and the board are plain objects (or JSON text) with camelCase keys; an enum with
data is an object with a `kind`. Sound goes in through a fast path, as an `Int16Array`. The exact shapes are in
[docs/javascript.md](javascript.md) and in the package's TypeScript declarations, `index.d.ts`.

> [!NOTE]
> The code in this lesson follows `index.d.ts` of the package. It is not run by the documentation check, which builds
> only Rust. The demo page of this site is the tested example.

```sh
npm install @fhr-den/symlab-shruti @fhr-den/symlab-ison
```

### Settings and start

The settings are the Rust draft in camelCase. Keys you leave out keep their defaults; unknown keys are refused.
`checkSettings` returns every problem, each with a readable `message`.

<!-- outline: browser -->
```js
import { Dictation, checkSettings } from "@fhr-den/symlab-shruti";

const settings = {
  language: "en",
  languages: [{ code: "en", scripts: ["latin"], decisive: ["left", "right", "no", "not"] }],
  recognisers: [{ name: "my recogniser" }],
  layout: { fields: [{ id: "notes" }] },
  liveWords: false,
};
const problems = checkSettings(settings);
if (problems.length > 0) throw new Error(problems.map((problem) => problem.message).join("\n"));

const { dictation, step } = Dictation.start(settings, Math.round(performance.now()));
handle(step);
```

### Sound from Ison

[Ison](https://github.com/fahara02/symlab-ison) captures the microphone as 16 kHz PCM frames, each with the sample it
starts at. Each frame becomes sound of the current part. A cut ends the part, for example at a pause or when the
person lets go of a button.

<!-- outline: browser -->
```js
import { startCapture } from "@fhr-den/symlab-ison";
import workerUrl from "@fhr-den/symlab-ison/worker.js?worker&url"; // Vite syntax
import workletUrl from "@fhr-den/symlab-ison/worklet.js?url";

let part = 0; // the part being spoken
let partStart = 0; // its first sample on the dictation's clock
let offset = 0; // samples of this part sent so far

const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
const [track] = stream.getAudioTracks();
const capture = await startCapture(track, {
  workerUrl,
  workletUrl,
  onEvent(event) {
    if (event.type !== "frame") return;
    // Copy now: Ison reuses event.pcm once onEvent returns.
    const pcm = new Int16Array(event.pcm.slice(0, event.samples * 2));
    handle(dictation.sound(Math.round(performance.now()), part, partStart, offset, pcm));
    offset += event.samples;
  },
});

/** Ends the part. */
function cut() {
  handle(dictation.step(Math.round(performance.now()), { kind: "cut", part, partStart, length: offset }));
  part += 1;
  partStart += offset;
  offset = 0;
}
```

### The wishes

`handle` does what the Rust host did in lesson 1. For a `hear` wish, take its sound with `dictation.wishSound(id)`,
give it to a recogniser, and answer. For a `place` wish, read `dictation.board()` and propose. For a `forget` wish,
drop that work. Then schedule a `tick` at `step.nextDeadline`, and show the board.

<!-- outline: browser -->
```js
let timer;

function handle(step) {
  for (const wish of step.wishes) {
    if (wish.kind === "hear") hear(wish);
    if (wish.kind === "place") answer(wish.id, { kind: "placed", items: placeAll(dictation.board()) });
  }
  clearTimeout(timer);
  if (step.nextDeadline !== null) {
    const wait = Math.max(0, step.nextDeadline - performance.now());
    timer = setTimeout(() => handle(dictation.step(Math.round(performance.now()), { kind: "tick" })), wait);
  }
  show(dictation.board());
}

function answer(wish, answer) {
  handle(dictation.step(Math.round(performance.now()), { kind: "result", wish, answer }));
}

async function hear(wish) {
  const sound = dictation.wishSound(wish.id); // Int16Array, wish.sampleRate samples a second
  try {
    const { text, confidence } = await myRecogniser(sound, wish.language, wish.words);
    answer(wish.id, { kind: "heard", text, confidence });
  } catch {
    answer(wish.id, { kind: "failed", why: "error" });
  }
}
```

`myRecogniser` is yours: a request to a speech service, or a model running in the page.

A placer for a first page puts every word into one field. `board.reading` lists the words in spoken order; words in
the person's items are theirs, so they are left out. Runs of words from the same source become spans:

<!-- outline: browser -->
```js
function placeAll(board) {
  const persons = new Set();
  for (const item of board.items.filter((item) => item.owner === "person")) {
    for (const span of item.spans) {
      for (let word = span.words.start; word < span.words.end; word += 1) {
        persons.add(`${JSON.stringify(span.source)}/${word}`);
      }
    }
  }
  const spans = [];
  for (const { source, word } of board.reading) {
    if (persons.has(`${JSON.stringify(source)}/${word}`)) continue;
    const last = spans.at(-1);
    if (last && JSON.stringify(last.source) === JSON.stringify(source) && last.words.end === word) {
      last.words.end += 1;
    } else {
      spans.push({ source, words: { start: word, end: word + 1 } });
    }
  }
  if (spans.length === 0) return [];
  return [{ place: { kind: "field", field: "notes", row: 0 }, spans }];
}
```

`show(board)` draws `board.items` (mark those with `certainty: "toConfirm"`), `board.questions` and the items with
`place.kind === "notPlaced"`. The [guide](guide.md#show-questions-and-doubt) says what a page must show. When the page
is done with a dictation, call `dictation.free()`.

## 4. Local models

A local recogniser runs on your own machine: no network, no cloud account. Two crates make that work:

- `shruti-hear` says what a recogniser is (the trait `Recognise`), checks any recogniser against that contract
  (`contract::check`), and drives a dictation for you (`Driver`): it keeps the clock, does every wish with your
  recognisers and placer, and ticks when a deadline falls due.
- `shruti-native` runs local models (sherpa-onnx, whisper.cpp, ONNX Runtime) in a worker process of their own. If a
  model's C++ runtime crashes, aborts or hangs, the hearing comes back as a failure, the worker is restarted, and the
  next recogniser in the order is asked. The dictation goes on.

This lesson first plugs a recogniser of your own into the driver. That part runs today. Then it swaps in a local model.

### A recogniser of your own

A recogniser hears one clip at a time: `hear(&mut self, request)` gets the sound, its sample rate, the language, the
word list and a time budget, and returns the text heard or a `HearFailure`. The contract is written on the trait;
its first rule is to refuse an empty clip before any runtime sees it.

<!-- compile: my_own_recogniser -->
```rust
//! A recogniser of your own, driven by `shruti_hear::Driver`.

use std::collections::BTreeMap;
use std::io::Write;

use shruti_core::{
    Command, FieldDraft, Frame, LanguageDraft, LayoutDraft, PartNo, Place, RecogniserDraft,
    SampleOffset, SampleRate, Samples, Script, Settings, SettingsDraft, Spoken,
};
use shruti_hear::contract::{ContractInput, check};
use shruti_hear::{
    Driver, HearFailure, Heard, Recognise, Request, RulePlace, SystemClock, World, refuse_empty,
};
use shruti_place::{Description, DescriptionDraft, FieldDescription, RulePlacer};

type Failed = Box<dyn std::error::Error>;

/// Stands in for a model: hears every clip as the same words.
struct MyRecogniser;

impl Recognise for MyRecogniser {
    fn hear(&mut self, request: &Request<'_>) -> Result<Heard, HearFailure> {
        refuse_empty(request)?;
        // A real recogniser gives `request.sound` to its model here, within `request.budget`.
        let text = Spoken::new("the left door is open.".to_owned());
        Ok(Heard {
            text,
            confidence: None,
        })
    }
}
```

### Settings and placer

The settings name the recogniser `"local"`; the driver finds it by that name. The placer is the `RulePlacer` of
lesson 2, wrapped in `RulePlace` for the driver.

<!-- compile: my_own_recogniser -->
```rust
fn settings() -> Result<Settings, Failed> {
    let draft = SettingsDraft {
        language: "en".to_owned(),
        languages: vec![LanguageDraft::new("en", &[Script::Latin])],
        recognisers: vec![RecogniserDraft::new("local")],
        layout: LayoutDraft {
            fields: vec![FieldDraft::plain("notes")],
        },
        live_words: false,
        ..SettingsDraft::default()
    };
    Settings::check(&draft).map_err(|problems| format!("{problems:?}").into())
}

fn placer(settings: &Settings) -> Result<RulePlace, Failed> {
    let draft = DescriptionDraft {
        fields: vec![FieldDescription {
            id: "notes".to_owned(),
            title: "Notes".to_owned(),
            other_names: Vec::new(),
            terms: vec!["door".to_owned()],
        }],
    };
    let description =
        Description::check(&draft, settings).map_err(|problems| format!("{problems:?}"))?;
    Ok(RulePlace::new(RulePlacer::new(description)))
}
```

### The driver

The driver owns the dictation. You send it commands without moments; it reads its clock, does the wishes each step
brings, and returns every step. Call `driver.tick()` when `driver.next_deadline()` comes.

<!-- compile: my_own_recogniser -->
```rust
fn main() -> Result<(), Failed> {
    let mut out = std::io::stdout().lock();
    let clock = SystemClock::new();
    let input = ContractInput::new(vec![300; 16_000], SampleRate(16_000), "en");
    let kept = check(&mut MyRecogniser, &clock, &input);
    writeln!(out, "contract kept: {}", kept.is_ok())?;

    let settings = settings()?;
    let mut recognisers: BTreeMap<String, Box<dyn Recognise>> = BTreeMap::new();
    let _ = recognisers.insert("local".to_owned(), Box::new(MyRecogniser));
    let world = World {
        recognisers,
        live: None,
        place: Some(Box::new(placer(&settings)?)),
        clock: Box::new(clock),
    };
    let (mut driver, _) = Driver::start(settings, world);
    let (part, part_start) = (PartNo(0), SampleOffset(0));
    let frame = Frame {
        part,
        part_start,
        offset: Samples(0),
        pcm: vec![300; 16_000],
    };
    let _ = driver.command(&Command::Sound(frame));
    let cut = Command::Cut {
        part,
        part_start,
        length: Samples(16_000),
    };
    let _ = driver.command(&cut);
    let _ = driver.command(&Command::Stop {
        next_part: PartNo(1),
    });
    for item in driver.dictation().board().items.iter() {
        if let Place::Field { field, .. } = &item.place {
            writeln!(out, "{}: {}", field.0, item.text.as_str())?;
        }
    }
    writeln!(out, "finished: {}", driver.dictation().is_finished())?;
    Ok(())
}
```

It prints:

<!-- output: my_own_recogniser -->
```text
contract kept: true
notes: the left door is open.
finished: true
```

The driver is synchronous: each wish is done inside the call that brought it. That keeps tests exact. A host that
must take sound while a part is heard runs the driver on a thread of its own, or does the wishes itself, as in
lessons 1 and 2.

### A local model

> [!IMPORTANT]
> To fill when [docs/native.md](native.md) is written. `shruti-native` is being built; nothing below names its API
> yet.

The steps will be:

1. **Choose a model.** Each model Shruti can load has a row in `docs/models.md`: publisher, source address,
   version, checksum and licence. Models are not in the repository; you download them from their publisher, and the
   checksum is checked before anything loads them.
2. **Build with the runtime you need.** Each runtime is a cargo feature of `shruti-native`, so you build only what
   you use. To fill: the feature names.
3. **Make the recogniser.** It implements `Recognise`, so it takes the place of `MyRecogniser` above, under the name
   the settings give it. To fill: how to point it at the model files.
4. **Check it.** Run `contract::check` on it with a clip of real speech, as above.
5. **Order the recognisers.** Put a cloud recogniser first and the local model after it, with
   `fallback: true` on the local one if its text should be shown as provisional. Or put the local model first and use
   no network at all.

## How the code here is checked

The code in these documents is kept true by `node site/build-docs.mjs`:

- A block copied from a file (lesson 1) must still be word for word in that file.
- The blocks of a program (lessons 2 and 4) are joined, built against the crates and run. Its printed output must
  match the output shown.
- The JavaScript of lesson 3 is not run by this check; it follows the package's `index.d.ts`, and the demo page is
  its tested counterpart.
- What is still to be written is marked "To fill", and names nothing that does not exist.
