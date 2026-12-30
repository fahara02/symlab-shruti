# Nadi (telemetry) and Ison upgrades: the spec (30 Dec 2026)

Neutral words, no host names. Budgets P1–P17 are the host's engine standard, in neutral words.

## Nadi

**Keep:** Prometheus `/metrics` stays the default. OTLP (traces + metrics) export is optional, off by default, one config switch.

**Correlation:** one id per dictation (`dictationId`) plus `partSeq`, and a W3C `traceparent` minted in the browser. It is carried browser → gateway → hub → host hooks (header) → committer pull → archive call. Every log line and span carries `dictationId`/`partSeq`, never content.

**Never in telemetry:** audio, text, words, names, person ids, tenant names. The host supplies a bounded `site` label; there are no per-person or per-dictation labels on metrics (cardinality). The ids above go only in traces and logs.

**Browser stats:** a `stats` message over the existing hub socket, not a new endpoint. It is sent every 30 s and at stop. The hub exposes it as metrics and passes it to the host on the commit pull (kind `deviceStats`). Fields:
- click→first-frame ms, stop→drained ms;
- kept-on-device parts/bytes;
- quota state, `silentSamples`, `discarded{why}`;
- long tasks over 50 ms (count and max);
- capture CPU sample (where measurable);
- JS heap sample;
- reconnects and catch-up rate.

**SLO metrics.** Fixed bucket bounds, written in code as constants:

| Budget | Measured where | Metric |
|---|---|---|
| P1 click→first frame journalled | browser | histogram |
| P2 speech→live words | hub (part start → first partial out) | histogram |
| P3 part end→record line saved | hub → committer ack | histogram |
| P4 network back→resumed | browser + hub | histogram |
| P5 catch-up speed | hub | gauge of ×real time, per catch-up |
| P6 samples lost | hub tiling check (phrase / notHeard / discarded / missing) | counter of `missing` samples; **must stay 0** |
| P7 duplicate lines | committer | counter of refused duplicates + counter of duplicates that got through (must be 0) |
| P8 long tasks | browser stats | counter |
| P10 memory | browser stats + hub RSS | gauge |
| P12 hub frame handling | hub | histogram |
| P13 restart RTO | hub (drain → ready → first resumed frame) | histogram |
| P14 consent withdrawn → all stopped | hub | histogram |
| P17 live-word churn | hub | counter of rewritten / emitted partial words |

P9 (capture CPU) is measured on a device rig. P11 is bytes per second per dictation. P15 and P16 (WER, key-term recall) are offline only, through Tula on the benchmark set, never in production.

**Alert hooks:** the hub emits a typed `alert` event when P6 > 0, P7 leaked > 0, or P13 > 5 s. The host decides who is told.

## Ison upgrades

**Opus, adaptive, measured first:**
- **Default stays PCM s16le 16 kHz** on good links. That is the source of truth today, and soundSha256 is defined on it.
- **Opus** (WebCodecs, 24–32 kbps, 20 ms frames, mono, 16 kHz) only when the link is weak or the catch-up backlog grows. It switches only at a part boundary, with a mark.
- **Gate before it is enabled:**
  - Tula on the 6 benchmark clips, encoded with ffmpeg at 24 and 32 kbps. Accept only if the WER rises by ≤ 0.5 percentage points absolute.
  - Key-term recall unchanged (P16).
  - No real-provider calls beyond one scored pass.
- **Hub side:**
  - The hub keeps the Opus packets as received (Ogg) for the archive. Smriti stores the original: lossy once, at the browser, never re-encoded.
  - Decoding to PCM happens in a sidecar process with a pinned libopus (crash isolation, no C in the hub). The decoded PCM is what recognisers that need PCM get.
  - For Opus parts, the digest is `opusSha256` over the packets, plus `soundSha256` over the pinned decoder's PCM.
- **Pass-through:**
  - Only to a recogniser whose docs say it accepts Opus or Ogg for that endpoint. Check each provider's current docs; don't assume.
  - As far as I know, realtime Scribe takes PCM or μ-law only, so the live path decodes. The batch endpoints that take files may accept Ogg Opus directly.
  - The router chooses per recogniser from a declared `accepts` list.

**Other Ison needs:**
1. **Device switch:** a `deviceChange{atSample, from, to, sampleRate}` mark. A new segment starts at that exact sample. No silent splice.
2. **Sample rate:**
   - Deterministic resampling to 16 kHz in the worklet, with a fixed filter: taps written as constants, so the same input gives the same output on every browser.
   - Covers 8 kHz Bluetooth HFP, 44.1 kHz and 48 kHz.
   - A rate change mid-recording is a device-switch mark.
3. **Processing state:**
   - Report `getSettings()` for echoCancellation, noiseSuppression and autoGainControl per track.
   - If the browser forces a setting the profile turned off, send a `processingForced{which}` mark and let the host decide. Never hide it.
4. **Mic loss / OS steal:**
   - Track `mute`, `ended` and `devicechange`, plus the iOS/Safari interruption.
   - Send a `micLost{atSample, why}` mark. Resume as a new segment.
5. **Clock:**
   - Count samples against AudioContext time.
   - Report drift above 0.5 % and dropped render quanta as a `gap{atSample, samples}` mark. A gap is never padded silently.
6. **Hints:** clipping (runs of ≥ 3 full-scale samples) and too-quiet (RMS below a set level for over 10 s), as hints to the UI. They never cut.
7. **Wake lock** while recording, and release on stop or refusal.
8. **CPU (P9):**
   - Worklet work is bounded per quantum.
   - A rig test on a mid Android: at most 5 % for capture, plus Opus when it is on.
