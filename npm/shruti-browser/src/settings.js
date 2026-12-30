// The worker's plain settings from the page's config (what openShrutiBrowser sends in `init`):
// kept apart from worker.js, which needs the browser, so a test can follow a page option all the
// way to the Coordinator that acts on it.

/** The Coordinator's settings that come straight from the page's options. */
export function workerSettings(config) {
  return {
    url: config.url,
    transport: config.transport ?? "ws",
    cutting: config.cutting,
    detector: config.detector ?? {},
    quotaEveryMs: config.quota?.everyMs,
    reportLost: config.journal?.reportLost !== false,
    speakerSilentMs: config.speakerSilentMs,
    handOver: config.handOver !== false,
    // The bridge settings for older hubs: those before this release refuse a cut or discard that
    // says `segment`, and those before 1.1.0-rc.8 a discard's range and why.
    segmentMarks: config.segmentMarks !== false,
    discardRanges: config.discardRanges !== false,
    shedPreviewsAtBuffers: config.shedPreviewsAtBuffers,
    nadi: config.nadi ?? {},
    // Sankshep, the compressed path: off unless the page asked (and the hub and Ison can).
    sankshep: config.sankshep ?? false,
  };
}
