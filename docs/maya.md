# Maya: the seeded fault simulator

Maya runs the browser engine's scenarios ([maya-scenarios.md](maya-scenarios.md): S1 to S21 and the fault matrix)
as seeded tests, against a fake hub and against the real `shruti-server`, and fails the build on any red result. It
is the package `@fhr-den/symlab-shruti-maya` in `npm/shruti-maya`: plain JavaScript, Node.js built-ins only.

## Running it

```sh
cargo build -p shruti-serve --features kantha --bin shruti-server  # the real hub (debug is fine)
export SHRUTI_SERVER=$PWD/target/debug/shruti-server
node npm/shruti-maya/bin/maya.js --hub both --profile fast --jobs 2  # what CI runs
node npm/shruti-maya/bin/maya.js --scenario S5 --seed 42 --hub fake
node npm/shruti-maya/bin/maya.js --matrix                   # the fault matrix: each row, what covers it
```

| Option | Meaning |
|---|---|
| `--scenario S5[,S6]` | Only these scenarios (`S1` … `S21`, `S4h`, and the matrix tests `MN`, `MR`, `MD`, `MD-offline`, `MD-crash`, `MS`, `MF`, `MQ`, `MR-hub`, `MP`). Default: all. |
| `--seed <n>` | The seed (0 to 4294967295). Default 1. A scenario run several times (S5) derives one seed per run. |
| `--hub fake\|real\|both` | Which hub. `both` runs the two side by side. The real hub needs `SHRUTI_SERVER`; without it every real run is `skipped`. |
| `--profile fast\|full` | `fast` (CI) scales long waits down; `full` (or `MAYA_FULL=1`) uses the lengths the scenarios name. |
| `--jobs <n>` | Scenarios run at once on each hub (1 to 8, default 1); each has its own hub and browsers. |
| `--json` | Every result with every check, as JSON on stdout. |

It prints one line per scenario and hub: `ok`, `red`, `emulated` (passed, but some of it was emulated; listed
below the table) or `skipped(<reason>)`, and the count of checks. The exit code is 1 when any result is red, 2 for a
bad argument. `MAYA_TRACE=1` prints every check as it is made.

## Seeds

Everything a scenario draws comes from its seed: where a network cut starts and how long it lasts (with its jitter),
the recogniser's answers and delays, kill points, the sound and its offsets. The generator is xoshiro128**, its
state filled from the seed by splitmix64; each purpose draws from its own stream (the seed and a label), so drawing
one more number for the sound never moves a cut. A red result prints `replay: seed=<n> scenario=<id> hub=<hub>`.
Running that scenario with that seed again draws exactly the same: the same sound, the same plan of faults, the same
scripted answers. What the seed cannot fix is how the operating system interleaves the threads (the real hub's, the
timers): a failure that depends on a race may need a few runs of the same seed.

## The fast profile

| Scenario | Full | Fast |
|---|---|---|
| S1 | 60 s of speech | 30 s |
| S4 | network cut 65 s ± 3 | 8 s ± 1 |
| S4h | hub down 60 s ± 3 | 6 s ± 1 |
| S5 | expiry 120 s, offline 130 s ± 3 | expiry 5 s, offline 6 to 7 s |
| MN | network off 10 s and 3 min | 10 s |
| orphan rows | recount at +180 s | recount at +18 s |

The fast profile keeps every rule; only the waits are shorter. The hub's own expiry is set to match (its
`[journal] expiry_seconds`).

## How it is built

- **The engine's own code.** Each emulated tab imports npm/shruti-browser's `index.js` and calls
  `openShrutiBrowser`; the shared worker is its `src/worker.js`, with the Coordinator, the Dictation, the Journal and
  the IndexedDB store unchanged, and the repository's own client (npm/shruti-client) talks to the hub. Node.js module
  hooks give each tab and each worker its own instance of these modules and its own globals (`navigator`,
  `indexedDB`, timers, `WebSocket`, `self`), by putting one line before the module's first line; line numbers do not
  move. Maya changes nothing in the engine.
- **The browser.** Web Locks (exclusive, `ifAvailable`, `steal`, `query`), IndexedDB (the part the journal uses, rows
  kept as structured clones, outliving tabs and workers), `SharedWorker`, or a dedicated `Worker` per tab where
  there is none (as a browser's: `postMessage`, `onmessage`, `terminate`, no `close`), page hide and show, and
  Ison-style captures: 20 ms frames on a `MessagePort`, `end` answered `drained`. A capture may also play Ison 1.4:
  its frames carry `segment`, and marks come on a schedule at an exact sample (the frame before ends there, so it
  may be short), a gap passing over source samples it never sends, a lost microphone sending no frame for a while.
- **The sound.** Synthetic speech, no recordings: words are voiced bursts (two tones under an envelope, a little
  noise), separated by short gaps; phrases by pauses; the room is a low hiss; digital silence is zeros. Every word's
  place is known to the sample, so a cut can be judged mid-word or not.
- **The fake hub** speaks the WebSocket protocol to the real client through a fake WebSocket and a fake network. It
  is modelled on the realistic hub of npm/shruti-browser's tests: in-order commits, a part that never came reported
  missing after a wait, events of a dropped link kept for its return, a dictation gone taking its undelivered events.
  Added: open and attach with `speakerPresent` and `takeOver`, roles (a non-speaker's sound is `notAllowed`), expiry,
  kill and restart (the journal kept, the sound lost, `sendAgainFrom` to the speaker), phrases with `soundSha256`,
  `saidAtMs`, `label`, `rehomedFrom` and `segment` (also on `notHeard` and `discarded`), and a missing run's `from` and
  `to` as the core says them.
- **WebSockets as a browser's.** For the real hub the emulated worker uses Node.js's WebSocket, made to fire
  `close` after every `error` as a browser does (Node.js 22's fires only `error` when a connection drops during the
  handshake).
- **The real hub** is `shruti-server` with a config Maya writes: its journal in files, its expiry from the profile,
  hearing through Maya's scripted recogniser served over HTTP (`kind = "http-json"`), reached through a fault proxy
  (`node:net`: cut, stall, delay, reset). Maya kills it with SIGKILL and starts it again on the same journal. For S9
  and S10 Maya also plays the host: the identify and authorise hooks, the admin token, the sound sink.
- **The scripted recogniser** answers from the sound alone (the same sound gives the same words in any dictation),
  with seeded delays and failures, and never invents words: a part without a voice gets empty text. It logs every
  call (length, level, word list), so a scenario can check that no silence and no scrap under 250 ms reached it.

## The common checks

Every scenario gets these, unless it says otherwise:

- **Zero loss.** Captured C = samples the captures handed to the worker; taken K = samples the worker took into parts
  (its own counter, scraps of discarded tails taken back out); heard H = samples of the parts that ended at the hub
  (phrases, `notHeard`, silence included as reason `unvoiced`, and parts without a voice whose cut the hub took and that ended with no event of their own). Red unless H = K, no
  `missing` event, and C − K (discarded tails, frames in flight when the worker stopped a capture) at most a tail per
  capture. Every phrase is as long as the cut sent for it.
- **Zero duplicates.** One end per part, followed through re-homes by `rehomedFrom`; the same `soundSha256` never twice.
- **Zero orphan rows** at +10 s after the parts ended, and counted again at +180 s (+18 s in the fast profile),
  straight from the emulated IndexedDB.
- **Truthful state.** No `micFailed` without a microphone error; no `speaking` without a live capture (a closed,
  crashed or hung page is not judged on its last state: it shows nothing any more).
- **No unhandled errors** in the process (the pages and workers run in it), none counted by a worker. An error of a
  tab or worker Maya killed is not counted: in a browser nobody would see it.
- **Bounded stop.** Each stop Maya measures (a stop pressed, a takeover, a page hidden, a revoke) lets the capture go
  within 200 ms.

A check that cannot be made is reported as `skipped(<reason>)`, never as ok.

## Emulated, and what needs a real browser

| What | How Maya emulates it | Still needs a real-browser run |
|---|---|---|
| S3 back/forward cache | `pagehide` and `pageshow` (`persisted`) dispatched to the page; the capture gives no frames in between | a real freeze of the page's timers; whether the browser keeps a page with a live microphone in the cache at all |
| S8 renderer crash | the tab's scope killed: its Web Locks let go at once, its timers, port and capture stop, no goodbye | the browser's own timing of releasing a crashed renderer's locks |
| S8 renderer frozen, locks held | the tab's scope frozen: nothing of the page runs, its capture gives no frames, its locks stay held (a hang, or a crash through DevTools that is slow to let them go); the viewer must see `speakerGone` within 0.5 s | a real hung renderer (its audio thread may go on, and then its tab is not gone); a real `Page.crash` |
| S8 stalled capture worker | the capture gives no frames for 400 ms, then goes on (the time stalled is not sound) | a real stall in Ison's worker, whose frames wait in its buffer and come in a burst |
| MR browser or OS restart | every scope killed, Web Locks gone, IndexedDB kept | a real restart, IndexedDB durability |
| MS laptop sleep | the capture gives no frames and the network stalls; the page's timers go on | a real sleep freezes the timers too |
| Microphones | Ison's capture contract on a `MessagePort`; S17 to S19 add Ison 1.4's marks (a device change, a microphone lost, a gap) at a chosen sample | real devices, unplugging, switching, and when a real Ison places its marks |

Matrix rows not covered yet are listed by `--matrix` with their reason (`not yet`).

## Cases in detail

- **S5 under `voicedRule: "share"`.** Runs 10 and 11 of S5 cut with `voicedRule: "share"`, so a part judged
  silent is discarded on the device. Its samples are neither taken nor lost (the worker's `silentSamples`); the
  part sequence of each dictation must stay continuous (every part number ends: phrase, `notHeard`, `discarded`,
  `missing`, or quietly); and when the discard command and the `discarded` event carry their range (`partStart`,
  `length`), phrases, `notHeard` and discarded ranges must tile the timeline and add up to every sample. Without
  those fields the last check is `skipped(needs discard ranges)`.
- **MQ, the device's room full mid-recording.** The engine's own quota (`quota: { softBytes, hardBytes }`, made in
  the worker from `navigator.storage.estimate`, which Maya answers from the journal's rows) reaches its hard cap
  while offline: the capture pauses at its exact sample (`quotaFull`); once the hub has the parts and the rows go,
  `resumeWanted` comes and the page speaks on from that sample. The parts must tile the source sound with no gap or
  overlap, each part's `soundSha256` its source samples', and the joined parts' digest the source's.

- **S17 to S19, Ison's marks.** A mark falls mid-part at a drawn sample, never on a frame's edge. The checks: the
  open part ends at that exact sample (red on a silent splice); the next part starts at the very next sample with the
  next number, or, after a gap, one number and the lost samples later (red on silent padding); it says its `segment`
  on its command and on the hub's event for it. For S19 the scenario names the loss it expects (the lost part, from
  where the last cut part before it ended to where the next part starts): the zero-loss check becomes "sample
  accounting (loss only where reported)", which allows that `missing` event and no other, and is red when it never
  comes.

- **S21, speakers.** The scripted recogniser, with `speakers`, gives words with times and a speaker each (the first
  speaker always saying more, so the speaker of a part is never a tie); the real hub reads them through
  `answer.word_speaker` and runs `[kantha]` with a sidecar (`src/kantha-failing-sidecar.js`) that exits at once, so its
  supervisor answers every part `Unavailable`. The fake hub gives the same speakers from the same script
  (`src/fake-speakers.js`). A real hub whose binary has no `kantha` feature refuses the config, and S21 is
  `skipped`.

## Adding a scenario

A scenario is a module in `npm/shruti-maya/src/scenarios/` exporting `{ id, name, run(ctx) }`, and optionally
`runs(profile)`, `cutting(ctx)`, `hubOptions(ctx)`, `hearing(ctx)`, `hubs` (with `skipReason`) and `noAccounting`.
`run` builds browsers (`ctx.browser()`), tabs (`openTab`, `open`, `attach`, `speak`), faults (`ctx.hub.net.cut()`,
`ctx.hub.kill()`, `tab.crash()` …) and records checks with `ctx.expect(name, condition, detail)`; the common checks
follow. Draw every number from `ctx.rand`.
