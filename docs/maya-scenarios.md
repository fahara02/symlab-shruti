# Maya scenarios: the browser-engine suite as seeded fault tests (30 Dec 2026)

Neutral wording, so this can go into a public repository. **Host** = the application that embeds the engine. **Speaker tab** = the page that holds the microphone.

**Every scenario runs against both the fake hub and the real hub, seeded and deterministic.** A red result blocks a release.

## Common pass criteria (apply to every scenario unless it says otherwise)

| Rule | What it means |
|---|---|
| **Zero loss (sample accounting)** | For each dictation: samples captured = samples heard + samples marked not heard + samples of discarded tails (counted separately). Per part: no part shorter than its journal rows say. |
| **Zero duplicates** | Each (dictationId, part) yields one phrase; across a re-home, the same `soundSha256` is never committed twice. |
| **Zero orphan rows** | The device journal is empty within 10 s after every part is confirmed (phrase, notHeard, discarded, missing), and after `synced()`. Count again at +180 s. |
| **Truthful state** | Every state the page shows is true (no `micFailed` without a microphone error; no `speaking` without a live capture). |
| **No unhandled errors** | No unhandled rejections or errors on the page or in the worker. |
| **Bounded stop** | Stopping the capture takes ≤ 200 ms (no drain timeout). |

## Scenarios

| # | Name | Setup | Fault | Pass criteria (in addition to the common ones) |
|---|---|---|---|---|
| S1 | Single speaker | 1 tab, 60 s of speech, the dictation profile (minPartMs 1500, lookBackMs 300, lookBackMarginMs 60) | none | first phrase ≤ 3 s after speech starts; 0 cuts at exactly hardMax; mid-word cuts ≤ 5 % of parts (from word timings); journal empty ≤ 50 ms after `synced()` |
| S2 | Two tabs, one dictation | tab A speaks; tab B attaches | B attaches; B takes over; A closes | B shows `speakerElsewhere`; after takeover A shows `replaced` and its microphone is released; when the speaker tab closes, the other shows `speakerGone` within 1 s |
| S3 | Back/forward cache | the speaker tab navigates away and back | page hide/show (bfcache restore if the browser does it) | it returns as a viewer; it never takes the speaker back by itself |
| S4 | Network cut 65 s | 1 tab speaking | the network is cut for 65 s mid-speech (proxy off), then restored | zero loss; resumed ≤ 2 s after restore; catch-up ≥ 4× real time; the kept-parts count is correct while offline |
| S4h | Hub down 60 s | 1 tab speaking | the hub process is killed for 60 s, then restarted | the capture survives; no `micFailed`; resend from the first unconfirmed part |
| S5 | Long outage with re-home | 1 tab speaking; expiry 120 s | offline 130 s (the dictation expires), then restored | re-home to a new dictation; every sample heard exactly once; `rehomedFrom` set on moved parts; **run ×5 with lookBackMs 0 and ×5 with 300** |
| S6 | No SharedWorker | as S2, with SharedWorker unavailable | as S2 | as S2; a plain `speak()` while another tab holds the speaker gives `speakerElsewhere` (never an error); a third tab shows the correct state |
| S7 | One microphone, two dictations | two tabs on two dictations | both try to speak; one takes over | the second shows `micElsewhere`; takeover across dictations works; no tail under 250 ms reaches a recogniser |
| S8 | Speaker tab crash | 1 tab speaking, 1 viewer | the speaker tab's renderer crashes; on a second dictation it freezes with its Web Locks still held (a hang, or a crash through DevTools that is slow to let them go) | the viewer shows `speakerGone` within 0.5 s in both: the worker sees the capture's frames stop, it does not wait for the lock; a third speaker tab whose capture stalls 400 ms is paused, then speaks again by itself, never told to stop, with nothing lost |
| S9 | Host admin API | the hub with host hooks | open, list, pull and ack commits, end; grant then revoke a person mid-speech; a wrong admin token or peer | each answer is as documented; a revoke closes the person's session ≤ 1 s with the host's reason; wrong token/peer refused before anything else |
| S10 | Sound forwarding | a profile with sound forwarding to a host sink | the sink answers 500 three times, then 204; then a sink answering 410 | every part arrives once, digest matching, with tenant and person headers; the spool is empty after; 410 releases the sound |
| S11 | Part labels and spoken time | 1 tab | `label("x")` mid-part; `label(null)` later | the open part is cut at the call; later parts carry the label until cleared; `saidAtMs` on every phrase, strictly increasing, within 50 ms of the audio clock |
| S12 | Second `speak()` in one tab | 1 tab speaking | `speak()` again with a new capture | the old capture stops and releases its microphone; the new one keeps speaking |
| S13 | Silence | 1 tab, profile `hearUnvoiced = "skip"` | 1 s of silence mid-speech; a 10 s fully silent recording | zero rows left; no phrase invented from silence: silence reaches no recogniser and ends as `notHeard` `unvoiced` |
| S14 | Look-back cut | as S1 | lookBackMs 0 vs 300 | with 300: 0 hard cuts landing at hardMax, 0 mid-word hard cuts, no measurable added live-word delay; every part whole |
| S15 | Key terms and quiet speech | a profile word list (10 terms), `hearUnvoiced` default (`ask`) | speech at −20 dB with gain control off; pure silence | quiet speech gets the list; silence gets none and no invented words, and ends as `notHeard` `unvoiced`, no phrase |
| S16 | Drain and restart | 1 tab speaking; the real hub with its admin listener | the hub drains (admin `POST /v1/admin/drain` or SIGTERM, by the seed; the fake hub's model of a drain), ends with 0, starts again on its journal | P13 (drain → ready → the first resumed frame the restarted hub takes) ≤ 5 s; the drained hub ends with 0 (never counted as a crash); the capture survives; no `micFailed`; zero loss, no duplicates |
| S17 | Microphone lost mid-part | 1 tab speaking through an Ison 1.4-style capture | `micLost` (muted, suspended or interrupted) mid-part, then no frame for about a second | the open part ends at the mark's exact sample; the next part starts at the very next sample with the next number (nothing padded) and says `segment: { after: "micLost", why }` on its command and on the hub's event; the speaking state said `micLost` |
| S18 | Device change with a new rate | as S17 | `deviceChange` to 8, 44.1 or 48 kHz mid-part, then the new device's `processing` and a `processingForced` | as S17, with `segment: { after: "deviceChange", sampleRate }`; the forced processing shows in the speaking state and the page hears every mark in order |
| S19 | Dropped render quanta | as S17 | a `gap` of one to three 48 kHz render quanta (43, 85 or 128 samples) mid-part | the open part ends at the mark; one part number is left for the lost samples and nothing is sent for it; the next part starts after them and says `segment: { after: "gap", why, samples }`; the hub reports exactly that part `missing`, ending where the next part starts; the accounting allows that loss and no other |
| S20 | Sankshep through a reconnect and a re-home | one tab speaks; the hub takes Sankshep (its welcome says so); the policy is forced to `opus`; Ison's encoder is the fake codec (the real hub decodes it with Maya's fake decoder sidecar) | the network drops for about a second mid-speech, then goes for longer than the dictation's expiry | the link comes back after the drop; the dictation is re-homed; Sankshep sounds are taken (none refused), also for the new dictation; the sample accounting finds nothing lost and no orphan rows stay |
| S21 | Speaker turns | one tab speaks; the scripted recogniser says who spoke each word (two speakers, the first saying more); the hub has speakers on (`[kantha]`), the real hub's Kantha sidecar failing at once on every start with a 30 s budget; later a viewer in another browser attaches | the page labels parts `interviewer`, then `guest`, then none | every phrase has its `speakers` after it, through `onSpeakers`; a labelled part is all its label's speaker, the same in every part and named by its role; an unlabelled part has the recogniser's runs as new speakers; numbers never change; the viewer gets the last speakers of every part; cut to phrase and phrase to speakers each under 5 s. A real hub built without the `kantha` feature skips it |

## Fault matrix (engine standard §5, neutral)

| Fault | Expected |
|---|---|
| Network off 10 s / 3 min / 30 min mid-speech | speech continues locally; "kept on this device: N min"; everything arrives on return |
| Speaker tab killed while recording | the next open shows the kept recording and sends it |
| Browser and OS restart | as above |
| A second tab on the same target | viewer; "listening in another tab"; explicit takeover only |
| A second device for the same person | as above, across devices; the takeover loses nothing (MD: the first device hands over its open part and look-back before the second is welcomed; MD-offline below) |
| Laptop sleep / phone lock | a typed state; resume or a clear stop; never silent |
| Microphone unplugged / switched | a discontinuity is marked; capture continues on the new device (S17, S18, S19: Ison 1.4's marks, emulated) |
| Hub restart / deploy | resume ≤ 5 s from the journals (S4h: killed; S16: drained, P13 ≤ 5 s); what the hub holds for a replaced speaker survives it (MD-crash); so does the host's view of a dictation: what it was opened with, its grants and the host's acks (MR-hub) |
| Host restart | commits wait in the hub; resume on start; exactly once |
| Host database down 5 min | commits wait (bounded hold); nothing lost; an alert |
| A recogniser down / slow | fail over to the next; the live pass may pause; the record never loses a part |
| Consent withdrawn mid-speech | every session stops ≤ 1 s; parts said before the withdrawal are kept (by `saidAtMs`) |
| Storage nearly full | a warning at the low mark; refuse a new recording at the high mark; never evict unconfirmed rows |
| Device clock jump | ordering by sample counters; no reordering |
| Site data cleared mid-recording | `keyLost` / `evicted` reported once; the hub records the parts as lost |

### Matrix tests with their own pass criteria

| # | Name | Setup | Fault | Pass criteria (in addition to the common ones) |
|---|---|---|---|---|
| MD | A second device for the same person | device 1 speaks; device 2 attaches as speaker | a plain `speak()` on device 2; then an explicit takeover | device 2 shows `speakerElsewhere` and a plain speak is refused; after the takeover device 1 shows `replaced`; zero loss: device 1's open part and look-back reach the hub before device 2 is welcomed (the hub-led handover) |
| MD-offline | The second device takes over while the first is gone | as MD | at the takeover device 1 drops off the network without a word and its speaking tab dies (its worker lives on); device 1 comes back 30 s later | device 2 is welcomed within the hub's handover wait (1.5 s, ≤ 3.5 s with the ticker); what device 1 kept is heard under its own part numbers and samples, inside what the hub held; zero loss, nothing `missing`; parts in order, none overlapping, the only gap the unused rest of the held sound |
| MD-crash | The hub dies while it holds the first device's parts | as MD-offline | as MD-offline, and the hub is killed (SIGKILL on the real hub; the fake hub's model of a crash, which keeps its journal and the hold in it and loses the sound) 1 to 3 s after device 2 was welcomed, and started again on its journal 2 to 4 s later; device 1 comes back 30 s after the takeover | device 2 is welcomed within the handover wait and resumes after the restart; nothing is reported `missing` while device 1 is away, across the restart (the hold is journalled and held again until the same moment); then as MD-offline: what device 1 kept is heard under its own numbers inside what the hub held, zero loss, nothing `missing`, no overlap |
| MR-hub | The hub restarts under a dictation the host opened | the real hub with the host's hooks and admin listener; the host opens a dictation for `person-a` of `tenant-1` with a label and grants the person every role; one tab speaks as that person | the host pulls the commits, acks the first half, and the hub drains and starts again on its journal files; from then on the host's authorise hook says no for the person | after the restart the admin list shows the profile, person, tenant, label and the acked seq as before; every commit, old and new, names the tenant and the person; the pull goes on after the last ack (every unacked commit comes again, no acked one); the speaker is let back by the grant kept over the restart; the trace, when the client sent one, is kept. The fake hub has no admin listener: skipped there, with S16 covering its model of a restart |
| MP | The first phrase reaches a waiting committer at once | the real hub with the host's hooks and admin listener; the host keeps one `GET /v1/admin/commits?waitMs=20000` outstanding from before it opens the dictation, acking each pull; one tab speaks | none (the next part is heard while the first phrase waits to be pulled) | the open's events wake the waiting poll; the first phrase is pulled ≤ 100 ms after its event's `at`. The fake hub has no admin listener: skipped there |

## Seeds and determinism

- Each scenario takes a seed that fixes:
  - network cut start and length (± jitter);
  - the recogniser's scripted answers and latencies;
  - kill points;
  - speech file and offset.
- A failure prints its seed and replays bit-for-bit.
- The real-hub runs use the scripted recogniser by default; only S1, S14 and S15 may use a real recogniser, once per release candidate.

## Maya

The suite runs as Maya, `npm/shruti-maya` ([maya.md](maya.md)): `node npm/shruti-maya/bin/maya.js --hub both
--profile fast` in CI and before every release (`MAYA_FULL=1` for the full lengths). A red result prints
`seed=<n> scenario=<id>`; that seed and scenario run it again. Scenarios Maya can only emulate in Node.js (S3, S8, a
browser restart, a laptop sleep) say so in its output, with what still needs a real-browser run; `--matrix` lists
each row of the fault matrix with what covers it, emulated or not yet.
