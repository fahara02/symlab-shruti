// Nadi on the device: the W3C traceparent of a dictation, and the stats its speaker reports to the
// hub over its own session (`{ kind: "stats", seq, ... }`) every 30 s and once at stop. Both are
// off unless the app turns them on (`nadi: { traceparent: true, stats: true }`). Nothing here is
// sound, text, a name or a person's id: only times, counts and sizes.

/** How often a speaker reports its stats. */
export const STATS_EVERY_MS = 30_000;
/** A page task longer than this counts as long (P8). */
export const LONG_TASK_MS = 50;
/** The most back-to-resumed times one report carries. */
export const RESUMED_MAX = 16;
/** Samples per millisecond of real time (16 kHz). */
const SAMPLES_PER_MS = 16;

/** A fresh version-00 traceparent: random trace and parent ids (never all zero), sampled. */
export function mintTraceparent(random = (bytes) => globalThis.crypto.getRandomValues(bytes)) {
  const hex = (size) => {
    let bytes = random(new Uint8Array(size));
    while (bytes.every((byte) => byte === 0)) bytes = random(new Uint8Array(size));
    return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  };
  return `00-${hex(16)}-${hex(8)}-01`;
}

/** True for a version-00 traceparent as the W3C trace context writes it. */
export function isTraceparent(value) {
  if (typeof value !== "string" || !/^00-[0-9a-f]{32}-[0-9a-f]{16}-[0-9a-f]{2}$/.test(value)) return false;
  const [, trace, parent] = value.split("-");
  return !/^0+$/.test(trace) && !/^0+$/.test(parent);
}

const whole = (ms) => Math.max(0, Math.round(ms));

/**
 * What one dictation's device measured since its last report. `now()` is a monotonic clock in
 * milliseconds. Counts are since the report before; each report has the next `seq`.
 */
export class DeviceStats {
  constructor(now) {
    this.now = now;
    this.seq = 0;
    this.clickAt = null;
    this.stopAt = null;
    this.backAt = null;
    this.heapBytes = null;
    this.clear();
  }

  clear() {
    this.clickToFirstFrameMs = null;
    this.stopToDrainedMs = null;
    this.silentSamples = 0;
    this.discarded = {};
    this.longTasks = 0;
    this.longTaskMaxMs = 0;
    this.reconnects = 0;
    this.resumedMs = [];
    this.catchUpPermille = null;
  }

  /** The person asked to speak (P1 starts). */
  clicked() {
    this.clickAt = this.now();
  }

  /** A captured frame reached the worker: the first after a click ends P1. */
  frame() {
    if (this.clickAt === null) return;
    this.clickToFirstFrameMs = whole(this.now() - this.clickAt);
    this.clickAt = null;
  }

  /** The capture stopped: stop to drained starts. */
  stopped() {
    this.stopAt = this.now();
  }

  /** Every part was sent and finished; true once per stop. */
  drained() {
    if (this.stopAt === null) return false;
    this.stopToDrainedMs = whole(this.now() - this.stopAt);
    this.stopAt = null;
    return true;
  }

  /** A part was discarded on the device ("silent" or "short"). */
  discard(why, samples) {
    if (why !== "silent" && why !== "short") return;
    this.discarded[why] = (this.discarded[why] ?? 0) + 1;
    if (why === "silent") this.silentSamples += samples;
  }

  /** The network came back for the speaker (P4 starts). */
  backOnline() {
    this.backAt = this.now();
    this.reconnects += 1;
  }

  /** What was kept was sent again and answered: P4 ends; `samples` replayed give the catch-up speed. */
  resumed(samples) {
    if (this.backAt === null) return;
    const ms = whole(this.now() - this.backAt);
    this.backAt = null;
    if (this.resumedMs.length < RESUMED_MAX) this.resumedMs.push(ms);
    if (samples > 0 && ms > 0) this.catchUpPermille = Math.round((samples * 1000) / (SAMPLES_PER_MS * ms));
  }

  /** What the speaking page measured: long tasks since its last word, and its heap now. */
  page({ longTasks = 0, longTaskMaxMs = 0, heapBytes = null } = {}) {
    if (Number.isSafeInteger(longTasks) && longTasks > 0) this.longTasks += longTasks;
    if (Number.isFinite(longTaskMaxMs)) this.longTaskMaxMs = Math.max(this.longTaskMaxMs, whole(longTaskMaxMs));
    if (Number.isSafeInteger(heapBytes) && heapBytes >= 0) this.heapBytes = heapBytes;
  }

  /** The next report as a hub command; the counts start again. */
  report({ keptParts = 0, keptBytes = 0, quota = "unknown", final = false } = {}) {
    this.seq += 1;
    const command = {
      kind: "stats",
      seq: this.seq,
      final,
      keptParts,
      keptBytes,
      quota: ["ok", "quotaLow", "quotaFull"].includes(quota) ? quota : "unknown",
      silentSamples: this.silentSamples,
      discarded: { ...this.discarded },
      longTasks: this.longTasks,
      longTaskMaxMs: this.longTaskMaxMs,
      reconnects: this.reconnects,
      resumedMs: [...this.resumedMs],
    };
    if (this.clickToFirstFrameMs !== null) command.clickToFirstFrameMs = this.clickToFirstFrameMs;
    if (this.stopToDrainedMs !== null) command.stopToDrainedMs = this.stopToDrainedMs;
    if (this.heapBytes !== null) command.heapBytes = this.heapBytes;
    if (this.catchUpPermille !== null) command.catchUpPermille = this.catchUpPermille;
    this.clear();
    return command;
  }
}

/**
 * Watches the page for long tasks (where the browser offers `longtask` entries) and reads its
 * JavaScript heap (where `performance.memory` exists). `take()` gives what was seen since the
 * last call. Capture CPU is not measurable from a page: it is never reported.
 */
export function watchPage(global = globalThis) {
  let longTasks = 0;
  let longTaskMaxMs = 0;
  let observer = null;
  try {
    if (global.PerformanceObserver?.supportedEntryTypes?.includes("longtask")) {
      observer = new global.PerformanceObserver((list) => {
        for (const entry of list.getEntries()) {
          if (entry.duration <= LONG_TASK_MS) continue;
          longTasks += 1;
          longTaskMaxMs = Math.max(longTaskMaxMs, entry.duration);
        }
      });
      observer.observe({ type: "longtask", buffered: false });
    }
  } catch {
    observer = null;
  }
  return {
    take() {
      const heap = global.performance?.memory?.usedJSHeapSize;
      const seen = { longTasks, longTaskMaxMs: whole(longTaskMaxMs), heapBytes: Number.isSafeInteger(heap) ? heap : null };
      longTasks = 0;
      longTaskMaxMs = 0;
      return seen;
    },
    stop() {
      observer?.disconnect();
    },
  };
}
