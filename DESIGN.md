# Symlab Shruti

Speech in, text in the right field out, with every sample and every word accounted for.
Shruti (শ্রুতি): what is heard. Beside Ison (the sound) and Kalam (the writing).

A standalone speech engine. Rust; the recognition models run on their C++ runtime. It knows no trade, form, person or
product. A host gives it sound and a layout; it returns words and where they belong. Usable as a Rust library and as a server.

## Purpose
A person speaks; the right words stand in the right field, quickly, and the person can trust them. Any product can use it:
it brings a sound source and a layout, and needs to know nothing about recognisers.

## Goals, in order
When two collide, the higher one wins.
1. **Right before fast.** A late word is a nuisance; a wrong side, number or "not" does harm.
2. **Nothing lost.** Neither sound nor words disappear without a report.
3. **Honest.** Doubt, gaps, fallback and failure are visible to the host, in a form it can show.
4. **Quick enough to feel live.** Words appear while the person still speaks.
5. **Works without the cloud.** With no network it continues on local models, and says so.
6. **Private.** No sound is kept, and no text or key goes into logs.
7. **Easy to put in.** Few concepts; a working dictation in about 30 lines; the same behaviour as library and as server.
8. **Any language, any layout.** Languages, word lists, decisive words, limits and recogniser order are settings.
9. **Small and cheap to run.** An ordinary server without a graphics card is enough.

Not goals: recording or archiving sound, telling speakers apart (Kantha's work: the hub's edge can carry its speaker
turns, `[kantha]`, beside the words and never in them), translating, summarising, writing text for the user, voice
commands for the rest of an application, training models, a user interface beyond the demo.

## Languages, in this order
1. Rust, with C++ for the model runtime. 2. Mojo or TypeScript, only where 1 is impossible. 3. Python, only if nothing else is.
Browser side: Ison (TypeScript) and a thin client. There is no Python in the engine.

## Guarantees
Each guarantee has its own attack file in `tests/guarantees/` of the crate that keeps it. A guarantee is written in the README only
when its attack file exists and passes.

### The six family guarantees
Same names and meaning as in the other Symlab libraries.

| Guarantee | What it means here | How it is kept | Attacked by |
|---|---|---|---|
| **1 Nothing throws** | No input, provider answer, model or callback can crash the engine. Every failure is a typed result. | No panics in our code (lints, and random input because lints do not catch all); every boundary catches; C++ models run in a worker process of their own, so even a crash inside them comes back as a result. | random commands and bytes, broken frames, absurd layouts, hostile provider answers, a worker that aborts |
| **2 Always keeps working** | After any fault the next phrase is heard normally. Nothing waits for ever. | Time budget on every wait; next recogniser in order; the worker is restarted and reads the kept sound again. | recognisers that fail or never answer, clock jumps; a native worker killed, aborted or hanging mid-phrase and restarted (`shruti-native`). Not tested: a full disk |
| **3 Action faults don't halt** | A failing listener, provider or placement does not stop the rest: words still arrive if placing fails; other dictations never notice. | Each action's fault goes into the step's list of failures and the step completes. | every result failing; a slow client dropped while the dictation and its other clients go on, and one slow hearing not holding other dictations' deadlines (`shruti-server`). Not tested: 50 sessions at once |
| **4 Atomic** | A phrase is there with its words and its places, or not at all. A placement changes all its items or none. | A step decides all its events first and applies them together; the server writes them to the journal before it answers. | a placement wrong in its last item; a journal record torn by a crash, cut back on restart so later records survive the next crash (`shruti-server`). Not tested: a kill at every single write |
| **5 Idempotent** | A frame, cut, answer or stop sent twice counts once. A phrase is never written or placed twice, and within a running engine never heard twice. | Client-made part numbers and sample offsets; a committed part is never heard again. | everything doubled, replayed, rebuilt at every point |
| **6 One step at a time** | Phrases come out in the order spoken, even when a later one is recognised first. A gap in the sound is reported at its exact sample, never papered over. | Parts are numbered by the client and committed in that order; offsets are checked at the door, as in Ison. | results in every order, lost, swapped and late frames, missing parts |

### Seven more, for speech

| Guarantee | Promise | How it is kept | Attacked by |
|---|---|---|---|
| **7 Every word is accounted for** | Each final word is in a field, in "not placed", in an open question, or was removed by the user. | Words have ids; the core counts after every step, and a placement that drops, doubles or overlaps a word is refused as a whole. Words that no accepted placement covers are "not placed". | placements that drop, double or swap words; undo, edit and delete in every order |
| **8 No word of its own** | Placed text is what a recogniser returned. Changes of form (18 for "eighteen", units, punctuation) come only from named rules, and each keeps its link to the words heard. | A placement gives spans, never text; the core builds the text from the spans. A rule is engine code with a name, so its output can be recomputed and checked; a model can choose a rule, never write its result. | a model that corrects, translates, summarises, or turns left into right |
| **9 The user's text is the user's** | What a person typed or corrected is never changed, moved or overwritten by the engine. | Every item has an owner. An edited item belongs to the person; a placement may add beside it, never change it. A placement prepared before the last edit or undo is refused. | typing while a placement is on its way; edit, undo and late results together |
| **10 Doubt is shown** | Provisional, fallback, low-confidence or disputed text is never presented as settled. | Status on every phrase; only a named event settles it. A second hearing that differs in a decisive word becomes a question. | hearings that differ in side, negation or number; fallback text; an answer in a foreign script |
| **11 Bounded** | Memory, waiting time, queues, retries and requests per phrase all have a limit, and one dictation cannot use up another's share. | Limits in settings with safe defaults; a limit reached is a typed answer. The limit per dictation is kept by the core, the total by the server. | hours of sound, stalled recognisers, huge layouts and answers; totals across dictations and quotas per caller refused with a typed answer (`shruti-server`). Not tested: one wild dictation among 50 |
| **12 Leaves nothing behind** | Sound is released once its part is done; when a dictation ends or expires its text is gone too. Logs and errors hold no sound, text or key. | One owner per buffer; heard text has a type whose `Debug` shows its length only; the journal has an expiry; secrets have a type that cannot be printed. | marked words searched for in every error and debug text; a whole dictation through the server with the memory journal leaves no file and no marked word in the log (`shruti-serve`). Not tested: files after a crash with the file journal |
| **13 Same in, same out** | The same commands, times and recogniser results always give the same events. | Pure core: no clock, chance or map order. Events have one stable encoding. | the same seed run twice, on Linux and on Windows, and rebuilt from the journal in the middle: encodings compared byte for byte |

### Limits, stated openly
- No engine can promise that recognition is right. 10 makes known doubt visible; it cannot find a mistake on which every recogniser agrees with confidence.
- 12 covers the engine. What a cloud recogniser keeps is decided by that provider and the host's contract with it.
- After a crash, a cloud request that left before its answer was written down may be made and billed again. The text still counts once.
- Releasing memory is not proof that no trace of it remains in the computer's memory.

## Parts
```
 sound ─► door ─► ordered parts ─► recognisers ─► commit ─► placer ─► events
          offsets  numbered by       budget, order,   atomic    spans     numbered,
          checked  the client        fallback,                checked   replayable
                                     second hearing
            └► live words (re-read every `live_every` of new sound; only what two readings agree on stands still)
```
| Crate | Holds | Depends on |
|---|---|---|
| `shruti-core` | the dictation as a pure state machine: commands in, events and wishes out. The door, ordered commit, recogniser order and budgets, output checks, live words, word accounting, owners, span checks and questions from second hearings. No clock, thread, network, file or unsafe. | nothing |
| `shruti-place` | layout matching, rules for changes of form, spoken corrections; it proposes placements, the core checks them | core |
| `shruti-hear` | recogniser interface, circuit breaker, cloud recognisers | core |
| `shruti-native` | the C++ models (speech detection, live words, fallback) in a supervised worker process | core |
| `shruti-server` | gRPC and WebSocket, journal, resume after a lost connection, total limits, settings, health, numbers for monitoring | all |
| `shruti` | the library people use | all |

The core holds word accounting and the checks of placements, because "every word has a place" is a fact about the dictation's state;
`shruti-place` only proposes. Because the core is pure, a whole dictation with every fault can be replayed from a seed, thousands of times a second.

## The core

### Time and settings
The core has no clock: every command carries the time in milliseconds. A time earlier than the last one counts as the last one.
All durations, limits, the recogniser order, languages, word lists, scripts and decisive words are settings, fixed at start.
Live words are read again every `live_every` of new sound (600 ms by default), counted in samples, so the result does not depend on timing.
Sound format is fixed per dictation at start (sample rate; mono PCM16); every frame and offset is checked against it.

### Sound at the door
- The client numbers its parts 0, 1, 2 … and every frame says its part, the part's first sample on the dictation's clock, and its offset in the part. A cut says the part's length, so a lost last frame is noticed.
- A frame at the expected offset is taken; one already had counts once; a part already committed hears nothing more.
- A frame past the expected offset: if the client keeps its sound (`keeps_sound` at start), it is refused with the expected offset and the client sends the missing range; otherwise it is taken and the gap is reported at its exact samples.
- A refused frame changes nothing: the offset does not move, and the same frame can be sent again.
- A part that never arrives is reported with its sample range once the parts after it are done and `part_wait` has passed; it does not hold the dictation up for ever.
- Sound per dictation has a limit (`kept_sound_ms_max`, rounded down to whole blocks); past it a frame is refused. The total over all dictations is the server's limit, so one stalled dictation cannot use up the room of the others.
- Sound lives until its part is done: committed and, when set, heard a second time. It is never in an event or the journal.

### Recognition
- Recognisers are tried in the order of the settings for the part's language, each with a time budget of its own. A part is given up only after each recogniser in the order was really asked and failed, timed out or was refused; one slow recogniser can never use up the time of the next. The part's budget only bounds the wait for a better or second answer once one answer is in hand. A late, double or unknown result is ignored.
- Word lists belong to a language and are sent only with parts of that language: a recogniser given an English list for a Bangla clip wrote an English word from the list in 17 of 24 runs (1 of 24 without).
- An answer is checked before it counts: letters of a script the language does not allow (above a share), more words than the sound can hold, or a text too long are refused, and the next recogniser is asked.
- Text from a recogniser marked as fallback is provisional (one dropped a "not" in our tests). Confidence below a setting is low.
- When set, a part is heard a second time by the next recogniser. If the two differ in a decisive word, the core raises a question. Which words are decisive (sides, negations, numbers, units …) is a setting per language.
- **Decision: no hearing of the whole dictation after stop.** It would need all the sound kept, against "no recording kept". Each part is heard a second time instead, while its sound is still there, which gives the same check without keeping a recording.

### Placement and words
- Every final word has an id (part, index). After every step each word of a committed phrase is in exactly one of: an item in a field, an item "not placed", an open question, or removed by the person (undo, or an edited item they deleted).
- A placement proposes items made of spans of heard words; the core builds the text. A placement is refused as a whole if a span is out of range, not on word boundaries, overlaps another, touches the person's text or a question, or if it was prepared before the last edit or undo.
- Words that an accepted placement does not cover are "not placed", and the miss is listed as a failure, because a missing word is an error.
- An edited item belongs to the person from then on. An undone phrase takes its words out; items built from it are removed, and their words from other phrases go back to "not placed".

### Events, journal and resume
- The core is a fold: `(state, command) → (state, events, wishes, failures)`. Events are numbered from 1 and alone determine the state that matters after a crash; the simulator checks at every step that rebuilding from the events gives the same state as the live run.
- The server writes events to the journal before it answers. The journal holds words, which are private text: it lives on the server's own disk, is deleted when the dictation ends or expires, and a host can choose memory only, which loses the dictation if the process dies.
- After a crash the server rebuilds the dictation from the journal; wish ids carry the number of the rebuild, so an answer to a wish from before cannot be taken for a new one. The client sends the sound again from the first sample not committed (`keeps_sound`); a client that keeps no sound gets the exact missing range reported.
- Live words are not numbered and not replayed.

## Rules for the code
- `#![forbid(unsafe_code)]` everywhere except the small edge of `shruti-native`.
- No unwrap, expect, panic, unchecked index or unchecked arithmetic outside tests. Workspace lints: `unsafe_code = "forbid"`; clippy `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `arithmetic_side_effects` denied, allowed in tests only. Lints do not catch everything that can panic (`copy_from_slice` with unequal lengths, `split_at`, allocation), so the random-input attack stays.
- Every queue has an end; a full one is an answer, not a wait.
- No sound, text or key in logs or error texts. No recording kept.
- Vocabulary, limits, order of recognisers and languages come from settings. Nothing about one trade or product in this repository.

## Targets to measure
Targets, not results. The README publishes only what was measured, with machine and method.

| What | Target |
|---|---|
| First live words after speech begins | 95 % within 2 s |
| Live words afterwards | refreshed about every 0.6 s |
| Final phrase after it ends, cloud recogniser | 95 % within 2.5 s; never longer than 9 s before the fallback or a reported failure |
| One sound, cut or tick command in the core | 99 % under 50 µs. A placement result is checked against the whole dictation, so it is measured apart, per 1000 words |
| Memory per dictation, with 60 s of waiting sound | under 4 MB, models not counted |
| Dictations at once on 4 cores, cloud recognisers | 100, without lost sound or missed limits |
| After a crash of the model process | the next phrase is heard within 3 s |
| Simulator | 1,000,000 seeded dictations without a broken guarantee before version 1.0 |

Recognition quality is measured apart: wrong words per language, and **decisive words wrong** (side, negation, number, unit) as a
number of its own. That second number decides which recogniser comes first in a language.

## Done means
Each guarantee has its attack file; the simulation passes a million seeded dictations; sound from Ison in a real browser reaches the
right fields for three layouts (report, form, note) on a page that holds nothing but the engine; the numbers above are measured
and written in the README.
