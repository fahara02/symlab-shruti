// What Ison (1.4 and later) says about the microphone besides its sound: marks, typed events at
// an exact sample on the same port as the frames. Ison 1.3 sends none, and its frames carry no
// `segment`: then nothing here runs and the capture behaves as before.
//
// - deviceChange, micLost, gap: the open part is cut at the mark's sample (no part spans two
//   capture segments, so nothing is spliced silently), and the next part says `segment`, why the
//   segment before it ended. A gap's samples never reached the capture: one part number is left
//   unsent for them and the next part starts after them, so the hub reports them as a `missing`
//   part with their range (reported loss, never padding). A microphone lost with nothing
//   captured loses nothing: the next part starts at the very next sample.
// - processing, processingForced: told to the page; a forced setting shows in the speaking state.
// - hint (clipping, tooQuiet, noWakeLock): told to the page only. It never cuts.

/** The marks that end a capture segment. */
const SEGMENT_ENDS = new Set(["deviceChange", "micLost", "gap"]);
/** Every mark the worker knows. */
const MARKS = new Set([...SEGMENT_ENDS, "processing", "processingForced", "hint"]);
/** A capture's own reason, as the hub takes it: 1 to 32 ASCII letters. */
const WHY = /^[A-Za-z]{1,32}$/;

/** True for a mark of Ison's: a known type at a whole sample. */
export function isMark(event) {
  return MARKS.has(event?.type) && Number.isSafeInteger(event.atSample) && event.atSample >= 0;
}

/** The samples a gap mark says never reached the capture (0 when it says none). */
export function lostSamples(mark) {
  return mark.type === "gap" && Number.isSafeInteger(mark.samples) && mark.samples > 0 ? mark.samples : 0;
}

/** What the first part after a segment's end says of it: `{ after, why?, samples?, sampleRate? }`. */
export function segmentOf(mark) {
  const segment = { after: mark.type };
  if (mark.type !== "deviceChange" && WHY.test(mark.why ?? "")) segment.why = mark.why;
  if (mark.type === "gap" && lostSamples(mark) > 0) segment.samples = lostSamples(mark);
  if (mark.type === "deviceChange" && Number.isSafeInteger(mark.sampleRate) && mark.sampleRate >= 0 && mark.sampleRate <= 768_000) segment.sampleRate = mark.sampleRate;
  return segment;
}

/**
 * Two segment ends with no sample between them: the later one is said, except that a gap is
 * never hidden by what came after it, and the samples of two gaps add up.
 */
export function mergeSegment(before, next) {
  if (!before) return next;
  if (before.after === "gap" && next.after === "gap") return { ...next, samples: (before.samples ?? 0) + (next.samples ?? 0) };
  if (before.after === "gap") return before;
  return next;
}

/** A segment as a command says it: only its known keys, each well formed; null when none. */
export function segmentField(segment) {
  if (!segment || !SEGMENT_ENDS.has(segment.after)) return null;
  const out = { after: segment.after };
  if (typeof segment.why === "string" && WHY.test(segment.why)) out.why = segment.why;
  if (Number.isSafeInteger(segment.samples) && segment.samples > 0) out.samples = segment.samples;
  if (Number.isSafeInteger(segment.sampleRate) && segment.sampleRate >= 0 && segment.sampleRate <= 768_000) out.sampleRate = segment.sampleRate;
  return out;
}

/**
 * A mark of the speaking capture. Every tab hears it (`{ t: "mark", dictationId, mark }`); a mark
 * that ends a segment cuts the open part at its sample first.
 */
export function fromMark(d, capture, mark) {
  const stats = d.env.stats;
  stats.marks = (stats.marks ?? 0) + 1;
  if (SEGMENT_ENDS.has(mark.type)) endSegment(d, capture, mark);
  else if (mark.type === "processingForced" && typeof mark.which === "string") {
    capture.forced.add(mark.which);
    d.changed();
  }
  for (const tabId of d.tabs.keys()) d.env.post(tabId, { t: "mark", dictationId: d.id, mark });
}

/**
 * The capture segment ends here: the open part is cut where it stands (every sample before the
 * mark is in, as Ison ends a frame at a mark), a gap's samples are passed over with a part number
 * of their own, never sent, and the next part says why.
 */
function endSegment(d, capture, mark) {
  const stats = d.env.stats;
  // Ison places the mark after the last sample of the segment: a mark anywhere else is counted.
  if (mark.atSample !== capture.taken) stats.markSkew = (stats.markSkew ?? 0) + 1;
  d.endOpen(capture).catch(() => {});
  const lost = lostSamples(mark);
  if (lost > 0) {
    // The lost samples' part: never sent, so the hub says it missing, from where the part before
    // ended to where the next one starts.
    capture.part += 1;
    capture.cutter.partStart += lost;
    capture.partStart = capture.cutter.partStart;
    d.nextPart = capture.part;
    stats.gapSamples = (stats.gapSamples ?? 0) + lost;
  }
  if (mark.type === "micLost") capture.micLost = typeof mark.why === "string" ? mark.why : "lost";
  // Another device: its processing is reported anew (a processing mark, then any forced).
  if (mark.type === "deviceChange") capture.forced.clear();
  capture.segment = mergeSegment(capture.segment, segmentOf(mark));
  d.changed();
}
