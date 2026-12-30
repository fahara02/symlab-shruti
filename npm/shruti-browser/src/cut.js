// Where to cut live sound into parts: a port of the shruti-cut crate, kept exact by the shared
// vectors (crates/shruti-cut/tests/vectors.json). Whole numbers only, as in Rust.

/** The default `gapMs`: past softMaxMs the pause that ends a part shrinks to this by hardMaxMs. */
export const GAP_MS_DEFAULT = 200;

/**
 * The default `lookBackMarginMs`: the look-back passes over the frames that end less than this
 * before hardMaxMs, so a quiet last frame does not leave the cut at the hard limit.
 */
export const LOOK_BACK_MARGIN_MS_DEFAULT = 60;

/**
 * The default `leadInMs`: when a voice starts after silence, the silence is cut this much before
 * the voice, so the speech part begins slightly before it.
 */
export const LEAD_IN_MS_DEFAULT = 100;

/** Speech-like: at least one frame in twenty a voice (voicedFrames * 20 >= frames), as the hub. */
export function speechLike(voicedFrames, frames) {
  return voicedFrames * 20 >= frames;
}

/**
 * The default `voicedRule`. "any": a part is voiced when any one frame was a voice, and silence
 * is cut like speech. "share": voiced when speech-like, and silence is merged.
 */
export const VOICED_RULE_DEFAULT = "any";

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
  const rule = policy.voicedRule ?? VOICED_RULE_DEFAULT;
  if (rule !== "any" && rule !== "share") problems.push('voicedRule must be "any" or "share"');
  const lead = policy.leadInMs ?? LEAD_IN_MS_DEFAULT;
  if (!(Number.isSafeInteger(lead) && lead >= 0 && lead <= 500 && lead <= policy.minPartMs - 20)) {
    problems.push("leadInMs out of bounds");
  }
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

/**
 * Cuts sound into parts as it arrives; the same sound gives the same cuts however it is split.
 * Under voicedRule "share", while the open part is not speech-like it is not cut at a pause: it
 * grows until a voice starts (then it is cut leadInMs before the voice, when at least minPartMs
 * lies before) or until hardMaxMs.
 */
export class Cutter {
  constructor(policy, detector = {}, rate = 16_000, start = 0) {
    const problems = checkCutPolicy(policy);
    if (problems.length > 0) throw new RangeError(problems.join("; "));
    if (!(rate >= 8_000 && rate <= 192_000)) throw new RangeError("sampleRate out of bounds");
    this.policy = {
      gapMs: GAP_MS_DEFAULT,
      lookBackMs: 0,
      lookBackMarginMs: LOOK_BACK_MARGIN_MS_DEFAULT,
      voicedRule: VOICED_RULE_DEFAULT,
      leadInMs: LEAD_IN_MS_DEFAULT,
      ...policy,
    };
    /** The last frames the look-back and the lead-in need: [level, voice]. */
    this.recent = [];
    this.detector = new Detector(detector);
    this.rate = rate;
    this.frame = Math.max(1, Math.floor(rate / 50));
    this.pending = new Int16Array(this.frame);
    this.pendingLength = 0;
    this.partStart = start;
    this.partSamples = 0;
    this.silenceSamples = 0;
    /** The open part's frames, and how many were a voice. */
    this.frames = 0;
    this.voicedFrames = 0;
    /** Called with (voiced) after each whole frame, for level meters. */
    this.onFrame = null;
  }

  /**
   * Takes samples; returns the parts that ended in them:
   * { partStart, length, voiced, voicedFrames, frames, why }.
   */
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

  /** The sound ended: the rest is the last part, if any. A shorter last frame counts as one. */
  end() {
    if (this.pendingLength > 0) {
      const voice = this.detector.hear(this.pending.subarray(0, this.pendingLength));
      this.count(voice, this.pendingLength);
    }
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
    const wasSilent = this.silent();
    this.remember(voice);
    this.count(voice, this.frame);
    this.onFrame?.(voice);
    if (voice && wasSilent) {
      const cut = this.cutAtOnset();
      if (cut) return cut;
    }
    const partMs = this.ms(this.partSamples);
    const p = this.policy;
    if (this.silent()) return partMs >= p.hardMaxMs ? this.cut("silence") : null;
    const pauseMs = this.ms(this.silenceSamples);
    let why = null;
    if (partMs >= p.hardMaxMs) why = "hardMax";
    else if (partMs >= p.softMaxMs && pauseMs >= this.pauseNeeded(partMs)) why = "breath";
    else if (partMs >= p.minPartMs && pauseMs >= p.longPauseMs) why = "longPause";
    if (why === "hardMax" && p.lookBackMs > 0) return this.cutBack();
    return why ? this.cut(why) : null;
  }

  count(voice, samples) {
    this.partSamples += samples;
    this.frames += 1;
    if (voice) {
      this.voicedFrames += 1;
      this.silenceSamples = 0;
    } else {
      this.silenceSamples += samples;
    }
  }

  /** Under "share", the open part has a frame and is not speech-like. */
  silent() {
    return this.policy.voicedRule === "share" && this.frames > 0 && !speechLike(this.voicedFrames, this.frames);
  }

  remember(voice) {
    const kept = Math.max(Math.floor(this.policy.lookBackMs / 20), Math.floor(this.policy.leadInMs / 20) + 1);
    this.recent.push([this.detector.level, voice]);
    while (this.recent.length > kept) this.recent.shift();
  }

  /**
   * Under "share", a voice started in a part that was not speech-like: cut leadInMs before the voice when what
   * is cut is at least minPartMs long; the lead-in and the voice's frame begin the next part.
   */
  cutAtOnset() {
    const carried = Math.min(Math.floor(this.policy.leadInMs / 20) + 1, this.recent.length);
    if (this.ms(this.partSamples - carried * this.frame) < this.policy.minPartMs) return null;
    return this.cutCarrying("silence", this.recent.slice(this.recent.length - carried));
  }

  /**
   * The hard cut moved back to the end of the quietest frame of the look-back (the earliest of
   * equals) that ends at least lookBackMarginMs before the hard limit; any frame of the look-back
   * when the margin leaves none.
   */
  cutBack() {
    const start = Math.max(0, this.recent.length - Math.floor(this.policy.lookBackMs / 20));
    const window = this.recent.length - start;
    const excluded = Math.ceil(this.policy.lookBackMarginMs / 20);
    const searched = window > excluded ? window - excluded : window;
    let quietest = start;
    for (let i = start + 1; i < start + searched; i++) if (this.recent[i][0] < this.recent[quietest][0]) quietest = i;
    return this.cutCarrying("hardMax", this.recent.slice(quietest + 1));
  }

  /** Cuts the open part without its last frames, `after`, which begin the next part. */
  cutCarrying(why, after) {
    const carried = after.length * this.frame;
    const voiced = after.filter(([, voice]) => voice).length;
    this.partSamples -= carried;
    this.frames -= after.length;
    this.voicedFrames -= voiced;
    const cut = this.cut(why);
    this.partSamples = carried;
    this.frames = after.length;
    this.voicedFrames = voiced;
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
    const cut = {
      partStart: this.partStart,
      length: this.partSamples,
      voiced: this.policy.voicedRule === "share" ? speechLike(this.voicedFrames, this.frames) : this.voicedFrames > 0,
      voicedFrames: this.voicedFrames,
      frames: this.frames,
      why,
    };
    this.partStart += this.partSamples;
    this.partSamples = 0;
    this.silenceSamples = 0;
    this.frames = 0;
    this.voicedFrames = 0;
    this.recent = [];
    return cut;
  }

  ms(samples) {
    return Math.floor((samples * 1000) / this.rate);
  }
}
