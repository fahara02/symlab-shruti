<h1 align="center">Symlab Shruti</h1>

<p align="center"><strong>Say it once. Find every word where it belongs.</strong></p>

<p align="center">
  <a href="https://fahara02.github.io/symlab-shruti/"><img src="https://img.shields.io/badge/demo-try%20it%20in%20your%20browser-f26a42" alt="Try the demo" /></a>
  <img src="https://img.shields.io/badge/status-0.1%20early-16100f" alt="Early release" />
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-16100f" alt="MIT licence" /></a>
</p>

Shruti (শ্রুতি) is Bengali for *what is heard*. It is a speech engine for one job: you talk, and the right words
land in the right boxes of a form, quickly, and in a way you can trust.

It sits between your microphone and your form. It does not try to understand you, summarise you or answer you. It
listens, keeps count, and refuses to make things up.

## The problem it solves

Speech recognition has become very good. Dictation that people can rely on has not, because most of the trouble
starts *after* the recogniser answers:

- A connection blinks and a sentence vanishes. Nobody is told.
- Two phrases come back in the wrong order, and the form reads like a riddle.
- A helpful model tidies "the **left** door" into "the right door", or drops a small "**not**".
- In a quiet room, the recogniser hears "Thank you for watching!" Nobody said that.
- You fix a field by hand, and a late answer quietly writes over your fix.

None of these looks like an error. Each one is a wrong record that someone signs.

Shruti is built so that these things cannot happen quietly. Every word that was heard ends up somewhere you can see:
in a field, in a short list of words it could not place, or in a question for you. It never writes a word of its own.
When two recognisers disagree about something that matters (a side, a "no", a number), it asks instead of guessing.

## Who it is for

Anyone who builds a product where people dictate into a form and a wrong word costs something:

- **Inspectors and surveyors** saying "left window, crack, twelve millimetres".
- **Repair and maintenance crews** filling in work orders with their hands full.
- **Warehouses and order desks** reading out items, counts and units.
- **Teams taking minutes**, who want "Decisions:" to start the decisions section.
- **Anyone who works hands-free**, or cannot type easily.
- **Places without reliable internet**: Shruti runs local speech models, on a server or in the browser.

If you need subtitles, a chatbot, a voice assistant, or a one-off transcript of a recording, other tools fit better.
Shruti is for forms.

## What it does for you

**It keeps every word.** Sound that arrives late or out of order is put back in place. A part that never arrives is
reported, with exactly where the gap is. Words that fit no field are shown as "not placed", never dropped.

**It shows doubt instead of hiding it.** Shruti can listen to each phrase twice, with two different recognisers. If
they agree, fine. If one heard "left" and the other "right", you get a question with both choices. Text from a
backup recogniser, or with low confidence, is marked "please check". Give it a third recogniser, and it asks that
one to settle the argument: if two of the three agree, the question comes with a suggested answer. You still decide.

**It never puts words in your mouth.** Whoever decides where words go (simple rules, or an AI model) can only point
at words that were actually heard. Shruti writes the text itself. A model cannot sneak in a word, turn "left" into
"right", or split "no" from the word it negates. Even "twenty five millimetres" becomes "25 mm" only through a
named, checkable rule, and stays linked to what was said.

**It respects your edits.** Once you change something by hand, it is yours. Shruti never touches it again.

**It takes corrections by voice.** Say "scratch that", and the last phrase is gone. "No, left" fixes the side you
just said. "Change twelve to fifteen" swaps the number. "Next row" and "go to notes" move you around the form.
The commands are a short, fixed list you set per language, because a guessing game is the last thing you want
while dictating.

**It listens harder where it matters.** When you are in the measurements box, the recogniser is told to expect
measurement words. In the side box, it expects "left" and "right".

**It copes with two languages in one breath.** Plenty of people switch between Bangla and English mid-sentence.
Turn it on, and a phrase in the other script is heard again by that language's recogniser, instead of being garbled
by the wrong one.

**It tells you when you are ready to sign.** One look shows what is still open: questions, words to check, words with
nowhere to go, any sound that was never heard. Nothing doubtful slips through by accident.

**It survives bad days.** A local speech model that crashes is restarted, and the dictation carries on. If the whole
program dies, the dictation can be rebuilt exactly from its record, and nothing is counted twice.

**It can tell you where each word came from.** With recognisers that report word timings, any word in a field can be
traced back to the exact moment it was said. In the demo, press ▶ on a slip to hear it again. That sound is the
page's own copy, kept in your tab for a few minutes; Shruti itself keeps no recording.

**It keeps an honest history.** The dictation's record turns into a plain account of what was heard, where each
word went, what you changed and when, and which questions you answered.

## See it

The demo runs entirely in your browser: say your name and your New Year wish, and watch a small speech model and
Shruti write them onto a card. No microphone? Type, or play a synthesized sample. Nothing you
say leaves your computer.

**[Open the demo →](https://fahara02.github.io/symlab-shruti/)**

## Use it

Shruti comes in a few pieces. Take what you need.

| You want to… | Use |
|---|---|
| Build dictation into a Rust program | the `shruti-core` crate, plus `shruti-place` for placing words by rules |
| Run speech models locally, on CPU | `shruti-native`: sherpa-onnx, whisper.cpp, ONNX Runtime or TensorFlow Lite, in a separate process that is restarted if it crashes |
| Plug in any recogniser, local or cloud | `shruti-hear`: one small interface, a test suite that tells you if yours behaves, and a ready-made client for Whisper-style transcription services |
| Let an AI model decide where words go | `shruti-place-ai`: Claude, or any OpenAI-compatible model including local ones, with the rules as a fallback. The model can only point at heard words |
| Know which recogniser to trust | `shruti-bench`: plays your recordings through each one and counts wrong words, with a separate count for wrong sides, negations and numbers |
| Dictate on a phone, write on a desktop | `shruti-server` (below) |
| Dictate in a web page | the npm package `@fhr-den/symlab-shruti`, with [Ison](https://github.com/fahara02/symlab-ison) for the microphone |

Every piece is published: the crates on [crates.io](https://crates.io/crates/shruti-core) with their documentation
on [docs.rs](https://docs.rs/shruti-core), and the browser package and the server client on npm as
[`@fhr-den/symlab-shruti`](https://www.npmjs.com/package/@fhr-den/symlab-shruti) and
[`@fhr-den/symlab-shruti-client`](https://www.npmjs.com/package/@fhr-den/symlab-shruti-client).

The **[tutorial](docs/tutorial.md)** walks you from a first dictation to local models in four short lessons. The
**[guide](docs/guide.md)** explains every idea and every setting. The **[FAQ](docs/faq.md)** answers the rest.

## Run it as a server

Speak into your phone and watch the form fill on the desktop: that is what the server is for. One dictation can
have several screens at once, a speaker and any number of viewers, each allowed only what its role allows. Drop the
connection, come back, and you carry on from the last thing you saw.

```sh
shruti-server --demo        # then open the address it prints
```

It speaks gRPC, WebSocket, and server-sent events or plain HTTP, over HTTP/1.1 or HTTP/2, with or without TLS, all
held to the same tests. Already have a server? Add Shruti's routes to it, or run the hub inside your own program.
Nobody gets in unless you say so, nothing is logged that was said, and a `/metrics` page counts everything except
words. The **[server guide](docs/server.md)** has the rest.

## How sure can you be?

Every promise above is written down as a numbered requirement and attacked by tests that try to break it. Before
each release, a simulator plays a million whole dictations with everything going wrong at once: lost sound, crashing
recognisers, confused placers, people editing mid-sentence, the program dying and coming back. It checks every step.
For each promise we also broke the code on purpose, to prove the tests notice.

The details are in [the guarantees](docs/guarantees.md), [the requirements](docs/requirements.md) and
[the research behind the design](docs/research.md).

## It is also quick and small

Handling a 100 ms slice of sound takes under a microsecond. Checking where a thousand words were placed takes under a
millisecond. A dictation needs about 2 MB, and about 3.5 MB with a full minute of speech waiting to be heard. That is
the engine itself; the speech models need what they need. (Measured on one server core; see the
[guide](docs/guide.md) for how.)

## What it cannot do

Honesty is part of the design, so:

- **It cannot know that a recogniser was wrong** if every recogniser makes the same mistake. It shows the doubt it can
  see; it cannot see doubt nobody had.
- **It only knows which words matter because you tell it.** Sides, "no", numbers: you list them for each language.
- **It does not know what your fields mean.** It checks that words are placed honestly, not that "left" belongs in
  this box rather than that one.
- **It does not keep recordings.** Sound is let go once it has been heard. What a cloud recogniser keeps is between you
  and that provider.
- **It is not certified.** It makes no claim of compliance with any standard. If you
  build something regulated with it, that product needs its own assessment.

## The Symlab family

Shruti is part of [Symlab](https://github.com/fahara02/symlab), small libraries that keep their promises:
[FSM](https://github.com/fahara02/symlab-fsm) for state machines, [Kalam](https://github.com/fahara02/symlab-kalam)
for writing to the page, [Ison](https://github.com/fahara02/symlab-ison) for capturing sound, and Shruti for hearing
it.

Want to help? Start with [CONTRIBUTING.md](CONTRIBUTING.md). Found a security problem? See [SECURITY.md](SECURITY.md).

MIT licence.
