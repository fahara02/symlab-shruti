# @fhr-den/symlab-shruti-browser

One [Symlab Shruti](https://github.com/fahara02/symlab-shruti) dictation shared by every tab and window of a browser
profile. A shared worker holds each dictation's session with the hub. Exactly one tab speaks into a dictation, and one
dictation has the device's microphone at a time. No tab is ever left silently doing nothing: each one is told its state
and why.

Not certified; no claim of compliance with any standard.

- **One speaker, one microphone.** A second tab that asks to speak is refused (`speakerElsewhere`, or `micElsewhere`
  when another dictation has the microphone). `takeOver` ("use it here") moves the speaker and the microphone
  cleanly. The old tab is told `replaced`; a dictation that loses the microphone pauses at its exact sample.
- **A tab that closes or crashes** loses its Web Lock. The dictation pauses at the last sample it got, and every other
  tab sees `speakerGone` and may take over. A speaking tab whose capture stops sending frames for 250 ms, without a
  `micLost` or a stopped audio context, counts as gone too, even while it still holds its lock (a frozen renderer, or a
  crash through DevTools that is slow to let it go). That tab is not told to stop: if its frames come back (its
  capture only stalled) and nobody else took over, the dictation goes on by itself, from the next sample.
- **The page never touches live sound.** The speaking tab hands [Ison](https://github.com/fahara02/symlab-ison)'s
  `sink` port to the worker, which cuts, keeps and sends the sound.
- **Sound is kept on the device** until the hub has finished each part, in Sanchay, the device journal (below). It is
  bounded by bytes and by age. After a reload, a lost network or a hub restart, it is sent again with the same part
  numbers. Every dropped row is reported (`gone`, `refused`, `revoked`, `age`, `room`, `purged`, `ownerPurged`,
  `discarded`), and another person's rows can never be read, sent or purged.
- **The cut** follows a fixed policy: shortest part, breath, long pause, soft and hard longest. The detector is
  whole-number arithmetic, ported from the `shruti-cut` crate and checked against its vectors.
- **Tokens** come from your `getToken(dictationId)`, asked again before every connection.

```js
import { openShrutiBrowser, micReadiness } from "@fhr-den/symlab-shruti-browser";
import { startCapture } from "@fhr-den/symlab-ison";

const shruti = await openShrutiBrowser({
  url: "https://hub.example",
  getToken: async (dictationId) => fetchTokenFromYourServer(dictationId), // { token, expiresInMs }
  journal: { owner: signedInPersonId, bytesMax: 200e6, ageMaxMs: 7 * 86400e3 },
  quota: { softRatio: 0.7, hardBytes: 500e6 }, // optional
  cutting: { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 },
  onDropped: (dropped) => log(dropped), // never content
  onJournal: (event) => show(event), // keyLost, evicted, quotaLow, quotaFull, quotaOk, ephemeralStorage
});

const dictation = await shruti.attach(dictationIdFromYourServer, "speaker");
dictation.onState((state) => render(state)); // speaking, paused, speakerElsewhere, micElsewhere, speakerGone, …
dictation.onMessage((message) => apply(message)); // hub events, live words, readiness
dictation.onSpeakers((speakers) => show(speakers)); // who spoke a part's words, when the hub has [kantha]

const { port1, port2 } = new MessageChannel();
const capture = await startCapture(track, { sink: port1 });
await dictation.speak(port2); // or takeOver(port2) for "use it here"
```

## Sanchay, the device journal

- **Keys.** Each recording has its own AES-GCM key, and every row its own fresh nonce. Recording keys are kept only
  wrapped by the person's wrapping key on this device: a non-extractable `CryptoKey` made at first use and kept in
  IndexedDB, bound to `journal.owner`. A different person on the same device gets a different wrapping key and never
  sees the other's rows.
- `shruti.rotateKey()`: new recordings use a new wrapping key; old rows stay readable until sent, then go. Nothing is
  sealed again.
- `shruti.signOut()`: deletes the person's keys only when every row is confirmed sent; otherwise it rejects with
  `unsentKept` (`error.detail`: `{ dictations, parts, bytes }`). `shruti.signOut({ discard: true })` deletes their rows
  too.
- **A lost key** (site data cleared, a profile reset): the app hears `keyLost { dictationId, parts, bytes }` once, the
  hub hears `lostOnDevice` (it records the parts as lost), and only then do the unreadable rows go.
- **Room.** `navigator.storage.persist()` is asked at first use, and `navigator.storage.estimate()` on a schedule and
  before each new recording. At the soft cap (default 70% of the quota) the app hears `quotaLow` and a new recording
  is refused with `quotaFull`. A recording under way goes on until the hard cap; then it pauses at its exact sample
  (tab state `quotaFull`, nothing dropped) and the speaking tab hears `onResumeWanted` once room frees. Rows the hub has
  not confirmed are never evicted to make room.
- **Eviction** is told once as `evicted` at the next start, against a small marker kept in a database of its own.
  Storage that will not outlive the session (persistence refused and a small quota: a private window) is told as
  `ephemeralStorage`; everything still works.
- **From an older version**: rows sealed under the old `journal.key` are still read with it when you pass it, sent and
  deleted, never sealed again; without it they are reported as `keyLost`. The IndexedDB database keeps its name and
  is upgraded in place.
- `import { Sanchay, MemoryStore, Quota } from "@fhr-den/symlab-shruti-browser/sanchay"` gives the journal on its own.
  See `docs/host-api.md` ("The browser client's device journal") for the formats.

## Ison's marks

With Ison 1.4 the capture also reports what happens to the microphone, as **marks** at an exact sample. The worker
feature-detects them (1.4's frames carry a `segment`), so with Ison 1.3 nothing changes.

- **`deviceChange`** (another microphone, or a new sample rate) and **`micLost`** (muted, ended, device lost, the
  system took the audio): the open part is cut at the mark's sample, and the next part starts at the very next sample.
  Nothing captured in between means nothing lost. That next part's `cut` (or `discard`) says why, in `segment`:
  `{ after: "micLost", why: "muted" }` or `{ after: "deviceChange", sampleRate: 44100 }`.
- **`gap`** (render quanta that never reached the worklet, or audio-clock drift): those samples were lost. The open
  part is cut at the mark, one part number is left for the lost samples and never sent, and the next part starts after
  them, saying `{ after: "gap", why: "dropped", samples }`. The hub reports that part `missing` with its range, so the
  loss shows in readiness and in the samples-lost budget (P6). Nothing is padded or spliced.
- **`processingForced`**: the browser turned on processing the profile turned off. It shows in the speaking state
  (`processingForced: ["echoCancellation"]`) until the next device, and the page hears it.
- **Hints** (`clipping`, `tooQuiet`, `noWakeLock`) go to the page only. They never cut.
- `dictation.onCaptureMark((mark) => …)` hears every mark as Ison sent it. While the microphone is lost, the speaking
  state says `micLost` (its why) until sound comes again.
- Ison 1.4 holds a screen wake lock while it records and lets it go at stop; when the browser refuses one, the page
  hears the hint `noWakeLock`.
- Older hubs refuse `segment`: set `segmentMarks: false` while they are in use. The parts are still cut at the marks,
  and a gap is still reported missing.
- Hubs before 1.1.0-rc.8 refuse a discard's `partStart`, `length` and `why`: set `discardRanges: false` while they are
  in use, and each discard says its part only.

## Sankshep (off by default, gated)

Sankshep is an optional compressed path: it uses the Opus codec (16 kHz mono, 20 ms packets, 24 to 32 kbps). It stays
off until the quality gate in `docs/sankshep.md` has passed. With `sankshep: true` (or `{ backlogMs, weakLink, force,
encodeTimeoutMs }`), start Ison with `sankshep: true` too; then a part may go as Sankshep when the link is weak or the
unfinished backlog grows, decided at the part's first sample, never mid-part. It needs the hub's welcome to say
`sankshep: true` and Ison's `sankshep` mark to say it can encode. A Sankshep part is kept on the device as PCM while it
grows (nothing is sent live), encoded whole at its cut by Ison's worker, kept beside its PCM as a sealed `sankshep` row,
and sent whole before its cut. If Ison cannot encode in time, or the hub answers `sankshep not decoded`, the part's
PCM goes instead. A part is never sent both ways, and a re-home moves its packets like any row.

## Notes

- The worker is `@fhr-den/symlab-shruti-browser/worker.js`. Serve it with a bundler that resolves its imports, and
  pass `workerUrl` if it does not sit beside the package.
- `decodeToPcm16(file)` decodes a recording on the page (workers cannot decode m4a or mp4). `dictation.feed(pcm)`
  then sends it exactly like live sound.
- `stats()` gives counters only, never sound or text: parts sent, kept, resent and dropped, bytes kept, reconnects.

This is a test build (`next`). Its types are in `index.d.ts`. The worker's logic is tested in Node, against a real hub
too; the browser's own pieces (SharedWorker, Web Locks, IndexedDB) are thin adapters around it.
