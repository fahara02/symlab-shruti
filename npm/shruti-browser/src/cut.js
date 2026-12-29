// Where to cut live sound into parts: a port of the shruti-cut crate, kept exact by the shared
// vectors (crates/shruti-cut/tests/vectors.json). Whole numbers only, as in Rust.

/** The default `gapMs`: past softMaxMs the pause that ends a part shrinks to this by hardMaxMs. */
export const GAP_MS_DEFAULT = 200;

/**
 * The default `lookBackMarginMs`: the look-back passes over the frames that end less than this
 * before hardMaxMs, so a quiet last frame does not leave the cut at the hard limit.
 */
export const LOOK_BACK_MARGIN_MS_DEFAULT = 60;

/** Bounds of a cut policy, by field, as the crate checks them. */
export function checkCutPolicy(policy) {
  const problems = [];
  const whole = (value) => Number.isSafeInteger(value) && value >= 0;
  for (const field of ["minPartMs", "breathMs", "longPauseMs", "softMaxMs", "hardMaxMs"]) {
    if (!whole(policy?.[field])) problems.push(`${field} must be a whole number of milliseconds`);
  }
  if (problems.length > 0) return problems;
  if (policy.minPartMs < 200) problems.push("minPartMs under 200");
  if (policy.breathMs < 100) problems.push("breathMs under 100");
  if (policy.longPauseMs < policy.breathMs) problems.push("longPauseMs shorter than breathMs");
  if (policy.softMaxMs < policy.minPartMs) problems.push("softMaxMs under minPartMs");
  if (policy.hardMaxMs < policy.softMaxMs || policy.hardMaxMs > 120_000) problems.push("hardMaxMs out of bounds");
  const gap = policy.gapMs ?? GAP_MS_DEFAULT;
  if (!(Number.isSafeInteger(gap) && gap >= 40 && gap <= policy.breathMs)) problems.push("gapMs out of bounds");
  const back = policy.lookBackMs ?? 0;
  if (!(Number.isSafeInteger(back) && back >= 0 && back <= 1000 && back <= policy.hardMaxMs - policy.minPartMs)) {
    problems.push("lookBackMs out of bounds");
  }
  const margin = policy.lookBackMarginMs ?? LOOK_BACK_MARGIN_MS_DEFAULT;
  if (!(Number.isSafeInteger(margin) && margin >= 0 && margin <= 1000)) problems.push("lookBackMarginMs out of bounds");
  return problems;
}

/** The speech detector: a frame's level against a floor learned from quiet frames. */
export class Detector {
  constructor({ ratioPercent = 300, levelMin = 300 } = {}) {
    if (!(ratioPercent >= 101 && ratioPercent <= 10_000)) throw new RangeError("ratioPercent out of bounds");
    if (!(levelMin >= 0 && levelMin <= 32_767)) throw new RangeError("levelMin out of bounds");
    this.ratioPercent = ratioPercent;
    this.levelMin = levelMin;
    this.floor = Math.floor((levelMin * 100) / ratioPercent);
    this.level = 0;
  }

  /** True when the frame is a voice. */
  hear(frame) {
    let sum = 0;
    for (let i = 0; i < frame.length; i++) sum += Math.abs(frame[i]);
    const level = frame.length === 0 ? 0 : Math.floor(sum / frame.length);
    this.level = level;
    const floor = this.floor;
    const threshold = Math.max(Math.floor((floor * this.ratioPercent) / 100), this.levelMin);
    const voice = level >= threshold;
    const rise = voice ? 4096 : 32;
    this.floor = level < floor ? level : floor + Math.floor((level - floor) / rise);
    return voice;
  }
}

/** Cuts sound into parts as it arrives; the same sound gives the same cuts however it is split. */
export class Cutter {
  constructor(policy, detector = {}, rate = 16_000, start = 0) {
    const problems = checkCutPolicy(policy);
    if (problems.length > 0) throw new RangeError(problems.join("; "));
    if (!(rate >= 8_000 && rate <= 192_000)) throw new RangeError("sampleRate out of bounds");
    this.policy = { gapMs: GAP_MS_DEFAULT, lookBackMs: 0, lookBackMarginMs: LOOK_BACK_MARGIN_MS_DEFAULT, ...policy };
    /** The last lookBackMs of frames: [level, voice]. */
    this.recent = [];
    this.detector = new Detector(detector);
    this.rate = rate;
    this.frame = Math.max(1, Math.floor(rate / 50));
    this.pending = new Int16Array(this.frame);
    this.pendingLength = 0;
    this.partStart = start;
    this.partSamples = 0;
    this.silenceSamples = 0;
    this.voiced = false;
    /** Called with (voiced) after each whole frame, for level meters. */
    this.onFrame = null;
  }

  /** Takes samples; returns the parts that ended in them: { partStart, length, voiced, why }. */
  push(samples) {
    const cuts = [];
    let at = 0;
    while (at < samples.length) {
      const take = Math.min(this.frame - this.pendingLength, samples.length - at);
      this.pending.set(samples.subarray(at, at + take), this.pendingLength);
      this.pendingLength += take;
      at += take;
      if (this.pendingLength === this.frame) {
        const cut = this.frameDone();
        if (cut) cuts.push(cut);
        this.pendingLength = 0;
      }
    }
    return cuts;
  }

  /** The sound ended: the rest is the last part, if any. */
  end() {
    if (this.pendingLength > 0 && this.detector.hear(this.pending.subarray(0, this.pendingLength))) {
      this.voiced = true;
    }
    this.partSamples += this.pendingLength;
    this.pendingLength = 0;
    if (this.partSamples === 0) return null;
    return this.cut("end");
  }

  /** Samples taken into the open part so far (the next cut's length if it fell now). */
  get openLength() {
    return this.partSamples + this.pendingLength;
  }

  frameDone() {
    const voice = this.detector.hear(this.pending);
    this.remember(voice);
    this.partSamples += this.frame;
    if (voice) {
      this.voiced = true;
      this.silenceSamples = 0;
    } else {
      this.silenceSamples += this.frame;
    }
    this.onFrame?.(voice);
    const partMs = this.ms(this.partSamples);
    const pauseMs = this.ms(this.silenceSamples);
    const p = this.policy;
    let why = null;
    if (partMs >= p.hardMaxMs) why = "hardMax";
    else if (partMs >= p.softMaxMs && pauseMs >= this.pauseNeeded(partMs)) why = "breath";
    else if (partMs >= p.minPartMs && pauseMs >= p.longPauseMs) why = "longPause";
    if (why === "hardMax" && this.policy.lookBackMs > 0) return this.cutBack();
    return why ? this.cut(why) : null;
  }

  remember(voice) {
    if (this.policy.lookBackMs === 0) return;
    const kept = Math.max(1, Math.floor(this.policy.lookBackMs / 20));
    this.recent.push([this.detector.level, voice]);
    while (this.recent.length > kept) this.recent.shift();
  }

  /**
   * The hard cut moved back to the end of the quietest recent frame (the earliest of equals) that
   * ends at least lookBackMarginMs before the hard limit; any recent frame when the margin leaves none.
   */
  cutBack() {
    const excluded = Math.ceil(this.policy.lookBackMarginMs / 20);
    const searched = this.recent.length > excluded ? this.recent.length - excluded : this.recent.length;
    let quietest = 0;
    for (let i = 1; i < searched; i++) if (this.recent[i][0] < this.recent[quietest][0]) quietest = i;
    const after = this.recent.slice(quietest + 1);
    const carried = after.length * this.frame;
    this.partSamples -= carried;
    const cut = this.cut("hardMax");
    this.partSamples = carried;
    this.voiced = after.some(([, voice]) => voice);
    let quietTail = 0;
    for (let i = after.length - 1; i >= 0 && !after[i][1]; i--) quietTail++;
    this.silenceSamples = quietTail * this.frame;
    this.recent = after;
    return cut;
  }

  /** Past softMaxMs: the pause that ends a part, from breathMs down to gapMs at hardMaxMs. */
  pauseNeeded(partMs) {
    const p = this.policy;
    const span = Math.max(0, p.hardMaxMs - p.softMaxMs);
    const past = Math.max(0, partMs - p.softMaxMs);
    const drop = Math.max(0, p.breathMs - p.gapMs);
    const shrink = span === 0 ? drop : Math.floor((drop * past) / span);
    return Math.max(0, p.breathMs - shrink);
  }

  cut(why) {
    const cut = { partStart: this.partStart, length: this.partSamples, voiced: this.voiced, why };
    this.partStart += this.partSamples;
    this.partSamples = 0;
    this.silenceSamples = 0;
    this.voiced = false;
    this.recent = [];
    return cut;
  }

  ms(samples) {
    return Math.floor((samples * 1000) / this.rate);
  }
}
