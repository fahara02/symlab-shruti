# Research behind Shruti

What published work says about the three hard parts of a dictation engine, and what Shruti takes from it.
Written in December 2026 from three reviews of papers, official documentation and source code.

Rules for this page:
- Only sources the reviews read in the original (the paper, its abstract, the official docs or the source code) are listed.
  Claims seen only in search summaries or vendor material are left out, or are marked **unconfirmed**.
- Numbers are the sources' own, on their own data. They are not measurements of Shruti.
- "Taken now" means it is in the code today and covered by tests. "Planned" means it is not built yet.

The three areas:
1. [Streaming recognition](#1-streaming-recognition)
2. [Placing words into fields](#2-placing-words-into-fields)
3. [Reliability engineering](#3-reliability-engineering)

---

## 1. Streaming recognition

### What the field does
- **Live words from models that read the sound again.** Whisper-type models read a growing buffer again at every step.
  The usual way to keep live words still is LocalAgreement-2: a word stands once two readings in a row agree on it.
  On English with 1 s steps this cost little accuracy (8.1 % wrong words against 7.9 % offline), but the latency is about
  twice the step plus the computing time, and the whole buffer is read again each time.
- **The last word is not settled.** SimulStreaming stops reading near the end of the buffer and drops the last word unless a
  small model says the word has ended. One cloud service waits by default until a number, date or amount has been fully
  spoken before it settles it; its own example is a live "30" that becomes a final "35".
- **Models that only append.** Newer models built for streaming keep their state and only add words. On a 32-core CPU, a
  0.6B cache-aware model reached about 7.3 % wrong words at about 0.56 s delay, faster than real time. Models built for
  whole files lost much more when cut into chunks. 8-bit weights cost almost nothing in accuracy.
- **Voting needs three.** ROVER aligns several transcripts and votes word by word. With two systems there is no majority,
  and in one 2026 study a ROVER ensemble made the error rate worse through inserted words.
- **Language models that rewrite transcripts invent text.** Plain prompting raised one character error rate from 5 % to
  53 %. Even with every guard the authors tried, about 6 % of the sentences the model changed had been right before.
- **Speech detection is small and fast.** Silero VAD is about 2 MB and needs under 1 ms per 30 ms chunk on one CPU thread.
  Detectors of the end of a turn (Smart Turn) are built for conversation, not dictation.

### Strongest sources
| Source | What it shows |
|---|---|
| whisper_streaming / LocalAgreement-n: https://arxiv.org/abs/2307.14743 | Agreement of two readings as a stability policy; its cost and latency |
| SimulStreaming: https://github.com/ufal/SimulStreaming | Dropping the last word until it has ended; its speed claim over whisper_streaming is **unconfirmed** |
| CPU streaming study: https://arxiv.org/abs/2604.14493 | Streaming models on CPU only; effect of chunking and of 8-bit and 4-bit weights |
| Voxtral Realtime: https://arxiv.org/abs/2602.11298 | Delay chosen at run time; word boundaries learned without a separate speech detector |
| Kyutai DSM: https://github.com/kyutai-labs/delayed-streams-modeling | Word times and a built-in end-of-speech detector |
| Speechmatics latency: https://docs.speechmatics.com/features/realtime-latency | Partials versus finals; holding a final until a number is complete |
| RECOVER: https://arxiv.org/abs/2603.16411 | ROVER making results worse; a model that may only choose, never write |
| LLM correction hallucination: https://arxiv.org/abs/2505.24347 | How often rewriting by a language model invents or changes text |
| Silero VAD: https://github.com/snakers4/silero-vad | Size and speed of a CPU speech detector |
| Smart Turn: https://github.com/pipecat-ai/smart-turn | Detecting the end of a phrase from meaning; built for conversation |
| whisper.cpp: https://github.com/ggml-org/whisper.cpp | Local runtime with speech detection built in; word times still experimental |

### What Shruti takes
| | What | Why |
|---|---|---|
| **Taken now** | Every recogniser in the order has a time budget of its own; a slow one cannot use up the next one's time | A recogniser that never answers must not stop the dictation |
| | A second hearing that differs in a decisive word raises a question; there is no vote between recognisers | Two systems cannot vote, and voting can make results worse (RECOVER) |
| | Hearings are compared word by word with per-language equivalents, so "18" and "eighteen" raise no question | Differences of form alone must not raise false questions |
| | The last live word and a trailing number are never settled early | SimulStreaming drops the last word; a live "30" may still become "35" |
| | No text of the engine's own: placed text is what a recogniser returned | Rewriting by a language model invents text (2505.24347) |
| | The C++ models run in a worker process of their own, so a crash comes back as a result (the `shruti-native` crate, not written yet) | Native runtimes do not promise to survive bad input or lack of memory |
| **Planned** | Word times (sample spans) on every heard word | Needed to align two hearings, to hear a short span again, and to check words per second |
| | Defences against text "heard" in silence or noise: a speech check before a part is sent, per-language lists of known invented phrases (marked low, never dropped silently), a repetition check | Whisper-type models return text for much non-speech; their built-in thresholds catch it poorly |
| | Confidence calibrated per recogniser and per language, used per decisive word | Raw confidence is over-confident and differs between recognisers |
| | Stability policy per recogniser: agreement of two readings for models that read again, the model's own finality for models that only append or for cloud finals | Agreement only adds lag to models that never revise |
| | Force the language per part; never let a recogniser guess it | Guessing on short parts is unreliable |
| | Measure flicker and the time from spoken to settled | Without numbers there is nothing to compare policies against |
| | **Unconfirmed:** a third hearing of only the disputed span, to pre-select one side of the question (still asked) | No study tests it for dictation |
| | **Unconfirmed:** TEN VAD for sharper ends of speech | Only the vendor's own benchmark |
| **Not taken, and why** | A language model that rewrites or corrects transcripts | It invents and changes correct text, even when guarded |
| | ROVER-style voting with two recognisers | Two systems cannot form a majority; voting can raise the error rate |
| | Turn detectors as the only way to cut parts | Built for conversation; a wrong cut in dictation can split a number or a "not" from its word |

---

## 2. Placing words into fields

### What the field does
- **Model writes, code searches.** Grounded extraction tools such as LangExtract let a model write the extracted text and then
  look for it in the source: exact match first, then a fuzzy match that accepts 75 % of the words. Text that cannot be found
  gets no position. The fuzzy step can attach a paraphrase to the wrong place.
- **Pointers instead of text.** Some APIs return positions taken from the source rather than generated text, so the pointer is
  always valid. Grammar-constrained decoding (for example a "copy a slice of this text" constraint) makes a malformed answer
  impossible to emit.
- **Open-ended spoken editing is far from reliable.** In the TERTiUS study, a system had to tell dictation from spoken commands
  and apply the edits; the best end-state accuracy was 55 % at 7 s, and 30 % for a small model at 1.3 s. Products use a small
  closed set of command phrases instead ("next field", "scratch that").
- **Changes of form go through a typed value.** Rule engines for turning spoken words into written form (Kestrel and
  Sparrowhawk, NeMo ITN) first classify words into a typed value (an amount, a unit, a date) and then write that value out.
  Mapping written characters back to spoken words afterwards is heuristic and breaks when words are reordered. Thutmose tags
  each spoken word with its written fragment, chosen explicitly because sequence-to-sequence models invent text.
  Duckling returns a typed value with the start and end of its source.

### Strongest sources
| Source | What it shows |
|---|---|
| Google LangExtract: github.com/google/langextract | Exact-then-fuzzy alignment of model-written text back to the source |
| Claude Citations: platform.claude.com/docs/en/build-with-claude/citations | Pointers extracted by the API, not generated; not combinable with structured outputs |
| "Toward Interactive Dictation" (ACL 2023): https://arxiv.org/abs/2307.04008 | Accuracy of open-ended spoken editing |
| Thutmose Tagger: https://arxiv.org/abs/2208.00064 | Written form attached to each spoken word; avoids invented text |
| Duckling: github.com/facebook/duckling | A rule-based parser that returns a typed value with source offsets |

### What Shruti takes
| | What | Why |
|---|---|---|
| **Taken now** | A placer gives spans of heard words, never text; the core builds the text | Removes the whole class of invented or misattached text that model-writes-code-searches allows |
| | A decisive word (a side, a negation, a number) stays in one item with the word after it, unless a sentence ends between them; a placement that splits them is refused | Every word can be accounted for while the meaning is lost |
| | An item that holds, stands beside or jumps over words of an open question names that question and is "to confirm" until it is answered | No item may look settled while a word in or next to it is disputed |
| | Words chosen in answer to a question keep the place of the words they replace | The answer must land where the words were spoken |
| **Planned** | A place for heading and command words ("summary:", "next field", "full stop"), still pointing at their word ids, visible and undoable | Today such words count as "not placed", a false failure on every heading |
| | A fixed set of correction phrases per language ("X no Y", "scratch that", "change X to Y"), marking the corrected words as superseded, shown struck through and restorable | Open-ended spoken editing is too unreliable to apply silently (TERTiUS) |
| | Named rules that can be recomputed: span → typed value → written form, stored as rule name, version and span; rules accept spoken and written input ("eighteen", "18", "18mg") | The typed value keeps the link to the heard words by construction |
| | Compare two hearings on rule values once rules exist, so "fifteen" and "fifty" still differ | Fewer and truer questions |
| | For model placers: numbered words in, and the placer echoes the words of each span, checked before the core sees it | Catches spans off by one, which the core cannot tell from right ones |
| | **Unconfirmed:** a named anchor (heading or term) on each item, with unanchored model items held "to confirm" | The evidence that showing sources helps people is indirect |
| | **Unconfirmed:** a finish summary of words not placed, open questions and items to confirm | Omissions are what reviewers miss most; no test for this engine yet |
| **Not taken, and why** | Fuzzy matching of model-written values back to heard words | Brings back the wrong-place and paraphrase errors that spans remove |
| | Open-ended spoken editing by a model | 30–55 % end-state accuracy |
| | Sequence-to-sequence or language-model rules for written form | Not recomputable, and they invent text |
| | Trained parsers as rules, unless frozen and versioned with the events | Otherwise the same input could give different events |

---

## 3. Reliability engineering

### What the field does
- **Deterministic simulation.** FoundationDB runs its real code in a single-threaded simulation where the network, disk, time
  and chance are all inputs. Each run draws its own configuration and fault rates and switches a random subset of injected
  faults on or off. Rates are tuned so too many faults do not trap the system in a small corner of its states. Counters record
  how many runs reached each rare condition.
- **Swarm testing.** Random configurations that leave features out found 42 % more distinct crashes in C compilers than the
  tuned default, because some faults hide others.
- **Safety, then liveness.** TigerBeetle's simulator draws fault rates per seed by default, then heals the system and checks
  that it converges within a bound. That second phase found a bug the first could never show.
- **"Sometimes" checks.** Antithesis distinguishes checks that must always hold from checks that must hold at least once:
  the second kind proves a situation was really reached.
- **The next deadline.** Sans-IO libraries (quinn-proto, str0m, Firezone) report when they next need to be woken, so the host
  sleeps exactly that long. Firezone names the bug to test for: a deadline that does not move after it is handled makes a busy
  loop.
- **Shrinking.** Hypothesis shrinks the sequence of random choices, so every smaller case is one the generator could have made.
- **Bounded proofs and mutation testing.** Kani checks small Rust functions for all inputs within bounds; practitioners keep
  harnesses small. cargo-mutants changes code and reports changes no test notices, and can run on changed lines only.
  Full proof tools (Verus) verified a few thousand lines in under 2.5 person-years.
- **Journals tear.** ALICE found 60 crash vulnerabilities in 11 widely used applications; LazyFS, which loses unsynced data and
  tears writes, found 8 new bugs in 7 systems.

### Strongest sources
| Source | What it shows |
|---|---|
| FoundationDB SIGMOD 2021 paper: https://www.foundationdb.org/files/fdb-paper.pdf | Simulation, per-run fault rates, condition counters, recovery check |
| FoundationDB, Simulation and Testing: https://apple.github.io/foundationdb/testing.html | Scale of simulation in practice |
| TigerBeetle VOPR source: https://raw.githubusercontent.com/tigerbeetle/tigerbeetle/main/src/vopr.zig | Fault rates drawn per seed; liveness phase |
| TigerBeetle, Simulation Testing for Liveness (2023): https://tigerbeetle.com/blog/2023-07-06-simulation-testing-for-liveness/ | A bug only the liveness phase found |
| Polar Signals, DST in Rust (2025): https://www.polarsignals.com/blog/posts/2025/07/08/dst-rust | State machines with time as input; keep the driver thin |
| S2, DST for async Rust (2025): https://s2.dev/blog/dst | Same seed twice, traces compared, in CI |
| Antithesis sometimes assertions: https://antithesis.com/docs/best_practices/sometimes_assertions/ | Checks that a situation was reached |
| Swarm testing (ISSTA 2012): https://www.cefns.nau.edu/~adg326/issta12.pdf | Leaving features out finds more bugs |
| Hypothesis reducer (ECOOP 2020): https://drops.dagstuhl.de/entities/document/10.4230/LIPIcs.ECOOP.2020.13 | Shrinking the sequence of random choices |
| quinn-proto Connection: https://docs.rs/quinn-proto/latest/quinn_proto/struct.Connection.html | `poll_timeout` / `handle_timeout` |
| str0m: https://docs.rs/str0m/latest/str0m/ | All time is external input; the deadline is an output |
| Firezone, sans-IO (2024): https://www.firezone.dev/blog/sans-io | Next deadline; the busy-loop bug |
| Kani paper (2026): https://arxiv.org/abs/2607.01504 ; usage: https://model-checking.github.io/kani/usage.html | Bounded proofs of Rust code without a Cargo dependency |
| BMC in practice (2026): https://arxiv.org/abs/2611.19267 | Small harnesses are what works |
| cargo-mutants: https://github.com/sourcefrog/cargo-mutants | Mutation testing, also on changed lines only |
| Atmosphere (SOSP 2025): https://mars-research.github.io/doc/2025-sosp-atmo.pdf | What a full proof costs |
| ALICE (OSDI 2014): https://www.usenix.org/conference/osdi14/technical-sessions/presentation/pillai | Crash vulnerabilities in real applications |
| LazyFS (VLDB 2024): https://www.vldb.org/pvldb/vol17/p3017-ramos.pdf | Testing with lost and torn writes |

### What Shruti takes
| | What | Why |
|---|---|---|
| **Taken now** | Swarm testing: the simulator draws its fault rates per seed, and some seeds turn whole fault classes off | Fixed rates sample the same mixture every time; some faults hide others |
| | Situation counters: the simulator counts how many runs reached each rare situation and fails if one is never reached | A count of green seeds says nothing about which dangerous combinations happened |
| | Every step reports its next deadline; a tick earlier than it changes nothing | The host can sleep exactly, and the exact boundary becomes testable |
| **Planned** | A strict decoder for the journal: rejects wrong version, overlong numbers, unknown tags, oversized lengths and trailing bytes; fuzzed from a separate crate so the core keeps no dependencies | After a crash the journal is the only input, and today it is never read back as bytes |
| | Torn and corrupted journal tests: a bad record at the end is a torn write and is cut off; a bad record before the end is a typed fault, never a silently shorter dictation | Journals are where crash bugs live (ALICE, LazyFS) |
| | Shrinking failing seeds to a short list of deliveries, printed as a ready test | A failing run of thousands of steps is hard to read |
| | cargo-mutants on changed lines in CI | Every line checked on every change, not only once per release |
| | The wasm32 build in the same-in-same-out digest comparison | Same out must hold on a 32-bit target too, not only on two 64-bit systems |
| | A liveness phase with a bound computed from the settings | A fixed generous limit can hide a wait far longer than the settings promise |
| | Kani proofs of small functions: encoding, unit arithmetic, small span checks, settings bounds | Proof for all inputs within bounds instead of sampling |
| **Not taken, and why** | Full proof tools (Verus, Creusot) for the core | They cost person-years and their own toolchains |
| | loom and Miri | The core has no threads and no unsafe code |
| | Snapshots of the journal | A dictation is bounded in size; add only with a measured need |
