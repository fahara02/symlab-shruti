// Sanchay's room on the device: how much the browser lets this origin keep, asked on a schedule
// and before each new recording, with what the journal wrote and freed counted in between.
//
// Two caps. At the soft cap (default 70% of the quota) the app is warned (`quotaLow`) and a NEW
// recording is refused (`quotaFull`); a recording already under way keeps writing. At the hard
// cap it pauses (`quotaFull`): its capture stops at its exact sample with nothing dropped, and
// it may go on once room is free again. Kept rows the hub has not confirmed are never evicted to
// make room. Storage that will not outlive the session (a private window, say) is told once
// (`ephemeralStorage`); everything still works.

/** Below this quota, with persistence refused, storage is taken as ephemeral (a private window). */
export const EPHEMERAL_QUOTA_BYTES = 300_000_000;

export class QuotaError extends Error {
  constructor(code, message, detail) {
    super(message);
    this.name = "QuotaError";
    this.code = code;
    if (detail !== undefined) this.detail = detail;
  }
}

/**
 * `estimate()` → `{ usage, quota }` (navigator.storage.estimate), `persisted` (what
 * navigator.storage.persist() answered on the page, or null when unknown). Caps: `softRatio`
 * (0.7), `softBytes` (a cap in bytes as well; the lower one counts), `hardBytes` (default
 * `hardRatio`, 0.9, of the quota). `onEvent(event)` hears every change of state.
 */
export class Quota {
  constructor({ estimate, persisted = null, softRatio = 0.7, softBytes, hardRatio = 0.9, hardBytes, ephemeralBelowBytes = EPHEMERAL_QUOTA_BYTES, onEvent = () => {} } = {}) {
    if (typeof estimate !== "function") throw new QuotaError("INVALID_OPTIONS", "quota.estimate must be a function");
    if (!(softRatio > 0 && softRatio <= 1)) throw new QuotaError("INVALID_OPTIONS", "quota.softRatio must be in (0, 1]");
    if (!(hardRatio > 0 && hardRatio <= 1)) throw new QuotaError("INVALID_OPTIONS", "quota.hardRatio must be in (0, 1]");
    for (const [name, value] of [["softBytes", softBytes], ["hardBytes", hardBytes]]) {
      if (value !== undefined && !(Number.isSafeInteger(value) && value > 0)) throw new QuotaError("INVALID_OPTIONS", `quota.${name} must be a positive whole number of bytes`);
    }
    this.estimate = estimate;
    this.persisted = persisted;
    this.softRatio = softRatio;
    this.softBytes = softBytes;
    this.hardRatio = hardRatio;
    this.hardBytes = hardBytes;
    this.ephemeralBelowBytes = ephemeralBelowBytes;
    this.onEvent = onEvent;
    /** The last estimate, and bytes written (less freed) since. */
    this.usage = 0;
    this.quota = 0;
    this.since = 0;
    this.known = false;
    /** "ok" | "quotaLow" | "quotaFull". */
    this.state = "ok";
    this.ephemeral = null;
  }

  /** The caps in bytes; with no quota known, only those given in bytes hold. */
  caps() {
    const hard = this.hardBytes ?? (this.quota > 0 ? Math.floor(this.quota * this.hardRatio) : Infinity);
    const ofQuota = this.quota > 0 ? Math.floor(this.quota * this.softRatio) : Infinity;
    const soft = Math.min(this.softBytes ?? Infinity, ofQuota, hard);
    return { soft, hard };
  }

  used() {
    return Math.max(0, this.usage + this.since);
  }

  /** What the app is told with each state. */
  status() {
    const { soft, hard } = this.caps();
    return {
      usageBytes: this.used(),
      quotaBytes: this.quota,
      softCapBytes: Number.isFinite(soft) ? soft : null,
      hardCapBytes: Number.isFinite(hard) ? hard : null,
      persisted: this.persisted,
    };
  }

  /** Asks the browser again. A failed estimate keeps the last one. */
  async refresh() {
    try {
      const { usage = 0, quota = 0 } = (await this.estimate()) ?? {};
      this.usage = usage;
      this.quota = quota;
      this.since = 0;
      this.known = true;
    } catch {
      // keep what was known
    }
    this.checkEphemeral();
    this.update();
    return this.state;
  }

  /** The journal wrote `bytes`. */
  wrote(bytes) {
    this.since += bytes;
    this.update();
  }

  /** The journal freed `bytes`. */
  freed(bytes) {
    this.since -= bytes;
    this.update();
  }

  update() {
    const { soft, hard } = this.caps();
    const used = this.used();
    const state = used >= hard ? "quotaFull" : used >= soft ? "quotaLow" : "ok";
    if (state === this.state) return;
    const was = this.state;
    this.state = state;
    this.onEvent({ kind: state === "ok" ? "quotaOk" : state, was, ...this.status() });
  }

  /** Persistence refused and a small quota: storage that ends with the session. Told once. */
  checkEphemeral() {
    if (this.ephemeral !== null || !this.known) return;
    this.ephemeral = this.persisted === false && this.quota > 0 && this.quota < this.ephemeralBelowBytes;
    if (this.ephemeral) this.onEvent({ kind: "ephemeralStorage", reason: "persistDeniedSmallQuota", ...this.status() });
  }

  /** Before a NEW recording: asks again, and refuses one at the soft cap or over (`quotaFull`). */
  async mayStart() {
    await this.refresh();
    if (this.state !== "ok") throw new QuotaError("quotaFull", "no room on this device for a new recording", this.status());
  }

  /** A recording under way may write until the hard cap. */
  mayWrite() {
    return this.state !== "quotaFull";
  }
}
