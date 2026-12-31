# Nadi: the hub's telemetry

Nadi (নাড়ি, the pulse) is how a host watches Shruti run: one trace per dictation from the browser
through the hub to the recognisers and the host, the device's own measurements, the budgets as
Prometheus metrics, typed alerts, and an optional OTLP export. Requirements: `REQ-NADI-001` to
`REQ-NADI-012` in [requirements.md](requirements.md).

What never goes into telemetry: sound, text, words, names, person ids or tenant names. Metric
labels are fixed names (budgets, sides, states, whys) and the host's own `site`; there is no label
per person or per dictation, so the number of series stays fixed. Dictation ids and part numbers
go only into traces, log lines and the committer's pull.

The core (`shruti-core`) is untouched: it has no clock and does no input or output. Every time is
read at the server's edge (`shruti-serve`) or in the browser.

## Contents

1. [Correlation: `traceparent`](#correlation-traceparent)
2. [The browser's `stats`](#the-browsers-stats)
3. [The budgets as metrics](#the-budgets-as-metrics)
4. [Alerts](#alerts)
5. [OTLP export](#otlp-export)
6. [Configuration](#configuration)
7. [What is not measured here](#what-is-not-measured-here)

## Correlation: `traceparent`

The browser mints one W3C `traceparent` per dictation (`nadi: { traceparent: true }` in
shruti-browser; random ids, sampled) and sends it in every hello of that dictation:

```json
{ "kind": "open", "profile": "notes", "role": "speaker",
  "traceparent": "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01" }
```

Over HTTP the `traceparent` header of `POST /v1/sessions` works too; the hello's field wins. The
JavaScript client sends it again on each of its own resumes. A value that does not fit the W3C
form (version `00`, 55 characters, lowercase hexadecimal, no id all zero) is ignored, as the
standard says: the hello is never refused for it.

The hub keeps the trace per dictation (bounded) and works out its own span: the same trace id and
flags, with a parent id hashed from the browser's, so it is the same on every run and every hub.
That span goes on, as the `traceparent` header, to:

| Where | How |
|---|---|
| HTTP recognisers (`kind = "http"`) | header on each hearing (`HttpRecogniser::set_trace`) |
| the host's vocabulary hook | header on its post |
| the host's sound sink (`forward_sound`) | header on each part, kept in the spool across restarts |
| the committer's pull | `traceparent` on every commit of the dictation and on `deviceStats` |

The host's committer passes the pull's `traceparent` on to its archive call, which completes the
chain browser → hub → host hooks → committer pull → archive. Spans of the OTLP export carry
`dictationId` and `partSeq` (the part number), and so does every alert's log line.

A gRPC session's hello carries it as `Hello.traceparent`.

Not traced: identify and authorise (they run before the hello is read), the cloud providers of Setu and the streaming recognisers (a third party's
service), and the native worker (a process on the same computer).

## The browser's `stats`

With `nadi: { stats: true }`, shruti-browser's speaker reports what the device measured over its
own session, every 30 s and once at stop (after every part is finished). It is a command the hub
answers itself; the engine never sees it.

```json
{ "kind": "command", "ask": 9, "command": { "kind": "stats", "seq": 3, "final": false,
  "clickToFirstFrameMs": 180, "keptParts": 2, "keptBytes": 64000, "quota": "ok",
  "silentSamples": 32000, "discarded": { "silent": 2, "short": 1 }, "longTasks": 3,
  "longTaskMaxMs": 120, "heapBytes": 41000000, "reconnects": 1, "resumedMs": [850],
  "catchUpPermille": 3500 } }
```

| Field | Meaning |
|---|---|
| `seq` | the dictation's report number; one at or below a report taken is `alreadyHad` and counts nothing |
| `final` | the report sent at stop |
| `clickToFirstFrameMs` | P1: speak asked to the first frame in the worker's journal, once per capture |
| `stopToDrainedMs` | stop to every part sent and finished |
| `keptParts`, `keptBytes` | what the device journal keeps now |
| `quota` | `ok`, `quotaLow`, `quotaFull` or `unknown` |
| `silentSamples` | samples judged silent and not sent, since the last report |
| `discarded` | parts discarded on the device, by why (`silent`, `short`), since the last report |
| `longTasks`, `longTaskMaxMs` | P8: page tasks over 50 ms since the last report, and the longest (where the browser offers `longtask` entries) |
| `heapBytes` | the page's JavaScript heap now (where `performance.memory` exists) |
| `captureCpuPermille` | capture CPU in thousandths; no browser API measures it, so shruti-browser never sends it |
| `reconnects`, `resumedMs` | reconnects since the last report, and P4 for each: network back to the replay answered (at most 16) |
| `catchUpPermille` | P5: the last replay's speed in thousandths of real time |

Every field but `seq` may be left out. Only the speaker may report (`notAllowed` otherwise). The
hub counts each report in the metrics and gives it once to the committer's pull:

```json
{ "kind": "deviceStats", "dictationId": "…", "tenant": "…", "onBehalfOf": "…",
  "traceparent": "00-…", "stats": { "seq": 3, "final": false, "keptBytes": 64000, … } }
```

A hub older than this release ends the session on the `stats` command and refuses a hello with
`traceparent`: turn the browser's `nadi` options on only once every hub is updated.

## The budgets as metrics

The budgets are on the hub's one exposition, `GET /metrics` (and the in-process snapshot), with
fixed bucket bounds written in `crates/shruti-serve/src/nadi/budgets.rs`. With `[nadi] site` set,
every series below carries `site="…"`.

| Budget | Measured where | Metric |
|---|---|---|
| P1 click → first frame journalled | browser stats | `shruti_click_to_first_frame_ms` histogram |
| stop → drained | browser stats | `shruti_stop_to_drained_ms` histogram |
| P2 speech → live words | hub: a part's first sound frame → its first live words | `shruti_speech_to_live_words_ms` histogram |
| P3 part end → record line saved | hub: the part's cut → the committer's ack of its phrase | `shruti_part_end_to_saved_ms` histogram |
| P4 network back → resumed | browser stats, and hub: a speaker attached again → its first frame | `shruti_back_to_resumed_ms{side="browser"\|"hub"}` histogram |
| P5 catch-up speed | browser stats (the last catch-up) | `shruti_catch_up_permille` gauge |
| P6 samples lost | hub: `missing` parts and gaps inside parts | `shruti_samples_missing_total` counter; must stay 0 |
| P7 duplicate lines | the committer's report | `shruti_duplicates_refused_total`, `shruti_duplicates_passed_total` (must stay 0) |
| P8 long tasks | browser stats | `shruti_device_long_tasks_total`, `shruti_device_long_task_max_ms` |
| P10 memory | browser stats and the hub | `shruti_device_heap_bytes_max`, `shruti_resident_bytes` (Linux) |
| P12 frame handling | hub, per sound frame | `shruti_frame_handling_us` histogram (microseconds) |
| P13 restart RTO | hub: start of a server that rebuilt dictations → first resumed frame | `shruti_restart_to_resumed_ms` histogram |
| P14 consent withdrawn → stopped | hub: `DELETE /v1/admin/grants` → its sessions ended | `shruti_consent_withdrawn_to_stopped_ms` histogram |
| P17 live-word churn | hub | `shruti_live_words_emitted_total`, `shruti_live_words_rewritten_total` |

Beside them: `shruti_device_stats_total`, `shruti_device_silent_samples_total`,
`shruti_device_discarded_total{why}`, `shruti_device_reconnects_total`, and the gauges of devices
heard from within 90 s whose last report was not final: `shruti_device_kept_parts`,
`shruti_device_kept_bytes`, `shruti_device_quota{state}`,
`shruti_device_capture_cpu_permille_max`.

The committer reports duplicates since its last report with `POST /v1/admin/duplicates`
`{ "refused": 2, "passed": 0 }` on the admin listener (204).

P9 (capture CPU) is measured on a device rig, P11 (bytes per second per dictation) from the sound
counters, and P15 and P16 (WER, key-term recall) offline with Tula on the benchmark set; none is
measured in production.

## Alerts

The hub raises a typed alert when a budget that must hold breaks:

| Budget | When | Value |
|---|---|---|
| `P6` | a part is missing, or a phrase or not-heard has gaps | the samples lost (0 when the missing part's end is not known yet) |
| `P7` | the committer reports a duplicate that got through | the duplicates |
| `P13` | the first resumed frame after a restart came after 5 s | the milliseconds |

Each alert is one log line (`shruti-server: alert budget=P6 value=1600 limit=0 dictationId=… part=3`),
a count in `shruti_alerts_total{budget}`, and an item in the next committer's pull without a
`tenant` filter (bounded, each once):

```json
{ "kind": "alert", "budget": "P6", "value": 1600, "limit": 0, "dictationId": "…", "part": 3,
  "site": "north-1" }
```

A recogniser failing on its key (the provider answered 401 or 403, or its streaming service said so) raises an alert
too, with the same reason as the metrics (`why` in `shruti_recogniser_failures_total` and
`shruti_recogniser_faults_total`, see [server.md](server.md#why-a-recogniser-fails)): at its first refusal, then at
most once a minute while it goes on, with the count of refusals since the last. It is one log line
(`shruti-server: alert budget=recogniserAuth recogniser=scribe why=auth status=401 count=1`), a count in
`shruti_alerts_total{budget="recogniserAuth"}`, and an item in the committer's pull:

```json
{ "kind": "alert", "budget": "recogniserAuth", "recogniser": "scribe", "why": "auth", "status": 401,
  "count": 1, "site": "north-1" }
```

`status` is `null` when the refusal came as the service's own message rather than an HTTP status. The recogniser's
name is the config's; no key, header or address is in it.

Who is told is the host's to decide.

## OTLP export

Off by default. With `[nadi.otlp]` the server posts OTLP/HTTP JSON every `every_seconds`:

- metrics to `<endpoint>/v1/metrics`: the same families as `GET /metrics`, counters as cumulative
  monotonic sums, gauges as gauges, histograms with their explicit bounds; a series whose
  Prometheus name ends in `_seconds` (kept in milliseconds) is sent as `…_ms`;
- with `traces = true`, one span per heard part (`shruti.part`, from its cut to its phrase, in the
  dictation's trace under the hub's span, with `dictationId` and `partSeq`) to
  `<endpoint>/v1/traces`; parts of dictations without a trace have no span.

The resource carries `service.name = "shruti-server"` and the `site`. It uses the HTTP client the
hooks already use; no OpenTelemetry crate is added. A failed post is logged (`otlp-failed`) and
dropped: the next export carries the cumulative numbers again; spans waiting are bounded.

## Configuration

```toml
[nadi]
site = "north-1"                       # optional: 1 to 64 letters, digits, '.', '_', '-'

[nadi.otlp]                            # optional: no export without it
endpoint = "http://127.0.0.1:4318"     # http:// or https://
every_seconds = 30                     # 5 to 3600
traces = false                         # spans of heard parts too
token_env = "OTLP_TOKEN"               # optional bearer token, read from the environment
```

In the browser:

```js
const shruti = await openShrutiBrowser({ url, journal, nadi: { traceparent: true, stats: true } });
```

## What is not measured here

- The hub's own catch-up speed (P5) is taken from the device's report; the hub does not yet time
  a catch-up itself.
- P13 starts at the new process's start, not at the old one's drain: the drain's own time is
  `shruti_drain_seconds` of the process before.
- P13 is timed once per dictation rebuilt from the journal at the start, by that dictation's own
  first resumed frame. A speaker that attaches again for any other reason (a takeover, a tab or
  worker handing over, a resend after a network blip) times P4 only, however long after the start.
- P3 ends at the committer's ack, the hub's view of "saved"; a committer that acks before its
  write is durable makes it shorter than the truth.
