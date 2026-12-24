# Symlab Shruti

Speech in, text in the right field out, with every sample and every word accounted for.
Shruti (শ্রুতি): what is heard. Beside Ison (the sound) and Kalam (the writing).

A standalone speech engine. Rust; the recognition models run on their C++ runtime. It knows no trade, form, person or
product. A host gives it sound and a layout; it returns words and where they belong. Usable as a Rust library and as a server.

## Languages, in this order
1. Rust, with C++ for the model runtime. 2. Mojo or TypeScript, only where 1 is impossible. 3. Python, only if nothing else is.
Browser side: Ison (TypeScript) and a thin client. There is no Python in the engine.

## The six guarantees, for speech
| Guarantee | What it means here | How it is kept | Attacked by |
|---|---|---|---|
| **Nothing throws** | No input, provider answer, model or callback can crash the engine. Every failure is a typed result. | No panics in our code (lints), every boundary catches; C++ models run in a worker process of their own, so even a crash inside them comes back as a result. | random bytes, broken frames, absurd layouts, hostile provider answers, a worker that aborts |
| **Always keeps working** | After any fault the next phrase is heard normally. Nothing waits for ever. | Time budget on every wait; next recogniser in order; the worker is restarted and reads the kept sound again. | worker killed in mid-phrase, provider hangs, disk full, clock jumps |
| **Action faults don't halt** | A failing listener, provider or placement does not stop the rest: words still arrive if placing fails; other dictations never notice. | Each action's fault goes into the step's list of failures and the step completes. | a listener that fails at every event, one of 50 sessions going wild |
| **Atomic** | A phrase is there with its words and its places, or not at all. A placement changes all its fields or none. | Work is prepared aside, then committed in one step with one number. | kill -9 at every write, failure in the middle of a placement |
| **Idempotent** | A frame, cut, answer or stop sent twice counts once. A phrase is never written, billed or placed twice. | Client-made part ids and sample offsets; the answer is kept and given again. | everything doubled, replayed, reconnected at every point |
| **One step at a time** | Phrases come out in the order spoken, even when a later one is recognised first. A gap in the sound is reported at its exact sample, never papered over. | One ordered queue per dictation; sample offsets checked at the door, as in Ison. | answers in every possible order, missing and swapped frames |

Two more rules that follow from them:
- **Every word has a place.** A final word ends in a field, in "not placed" or in a question. The engine counts; a word that is missing is an error.
- **The engine never writes a word of its own.** Placed text is cut from what was heard, checked character by character. So left/right, "no" and numbers cannot be changed by the placement model.

## Parts
```
 sound ─► door ─► cutter ─► ordered queue ─► recognisers ─► commit ─► placer ─► events
          offsets  phrases   one per           budget, order,   atomic    spans     numbered,
          checked            dictation         fallback                   checked   replayable
                     └► live words (re-read every 600 ms, only the settled part stands still)
```
| Crate | Holds | Depends on |
|---|---|---|
| `shruti-core` | the dictation as a pure state machine: commands in, events and wishes out. No clock, thread, network, file or unsafe. | nothing |
| `shruti-place` | layout, spans, rules, checking a model's answer, corrections, questions | core |
| `shruti-hear` | recogniser interface, order, budgets, circuit breaker, output checks; cloud recognisers | core |
| `shruti-native` | the C++ models (speech detection, live words, fallback) in a supervised worker process | core |
| `shruti-server` | gRPC and WebSocket, resume after a lost connection, settings, health, numbers for monitoring | all |
| `shruti` | the library people use | all |

Because the core is pure, a whole dictation with every fault can be replayed from a seed, thousands of times a second.

## Rules for the code
- `#![forbid(unsafe_code)]` everywhere except the small edge of `shruti-native`.
- No unwrap, expect, panic, unchecked index or unchecked arithmetic outside tests: enforced by lints, not by promise.
- Every queue has an end; a full one is an answer, not a wait.
- No sound, text or key in logs or error texts. No recording kept: sound lives until its phrase is committed.
- Vocabulary, limits, order of recognisers and languages come from settings. Nothing about one trade or product in this repository.

## Done means
Each guarantee has its attack file in `tests/guarantees/`; the simulation passes a million seeded dictations; sound from Ison in a real
browser reaches the right fields for three layouts (report, prescription, note) on a page that holds nothing but the engine; numbers for speed, memory and wrong
words are measured and written in the README.
