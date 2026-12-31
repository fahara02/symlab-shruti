// @fhr-den/symlab-shruti-browser: the page's side. Each tab connects to one shared worker that
// holds every dictation of the browser profile; the tab holds a Web Lock for its own life, so the
// worker knows when it closes or crashes. See index.d.ts.

import { checkCutPolicy } from "./src/cut.js";
import { STATS_EVERY_MS, watchPage } from "./src/nadi.js";
import { sankshepSettings } from "./src/sankshep.js";

export { checkCutPolicy };

export class ShrutiBrowserError extends Error {
  constructor(code, message, detail) {
    super(message);
    this.name = "ShrutiBrowserError";
    this.code = code;
    if (detail !== undefined) this.detail = detail;
  }
}

function check(options) {
  if (typeof options?.url !== "string") throw new ShrutiBrowserError("INVALID_OPTIONS", "url is required");
  if (options.cutting !== "engine") {
    const problems = checkCutPolicy(options.cutting);
    if (problems.length > 0) throw new ShrutiBrowserError("INVALID_OPTIONS", `cutting: ${problems.join("; ")}`);
  }
  const j = options.journal;
  if (j !== undefined && j !== false) {
    if (typeof j.owner !== "string" || j.owner === "") throw new ShrutiBrowserError("INVALID_OPTIONS", "journal.owner is required");
    if (j.key !== undefined && typeof j.key !== "function") throw new ShrutiBrowserError("INVALID_OPTIONS", "journal.key must be a function (it only opens rows of an older version)");
  }
  const n = options.nadi;
  if (n !== undefined) {
    if (n === null || typeof n !== "object") throw new ShrutiBrowserError("INVALID_OPTIONS", "nadi must be an object");
    for (const name of ["stats", "traceparent"]) {
      if (n[name] !== undefined && typeof n[name] !== "boolean") throw new ShrutiBrowserError("INVALID_OPTIONS", `nadi.${name} must be true or false`);
    }
  }
  try {
    sankshepSettings(options.sankshep);
  } catch (error) {
    throw new ShrutiBrowserError("INVALID_OPTIONS", error.message);
  }
  const q = options.quota;
  if (q !== undefined) {
    if (q.softRatio !== undefined && !(q.softRatio > 0 && q.softRatio <= 1)) throw new ShrutiBrowserError("INVALID_OPTIONS", "quota.softRatio must be in (0, 1]");
    for (const name of ["softBytes", "hardBytes", "everyMs"]) {
      if (q[name] !== undefined && !(Number.isSafeInteger(q[name]) && q[name] > 0)) throw new ShrutiBrowserError("INVALID_OPTIONS", `quota.${name} must be a positive whole number`);
    }
  }
}

/** Sankshep's option as data the worker can be sent (off: false). */
function sankshepData(value) {
  const settings = sankshepSettings(value);
  if (!settings) return false;
  const { policy, ...data } = settings;
  return data;
}

/** Opens this tab's door to the shared worker. */
export async function openShrutiBrowser(options) {
  check(options);
  if (!globalThis.navigator?.locks) throw new ShrutiBrowserError("NO_LOCKS", "Web Locks are missing: one speaker per device cannot be promised");
  if (typeof SharedWorker !== "function" && typeof Worker !== "function") throw new ShrutiBrowserError("NO_WORKER", "no worker in this browser");
  // Persistence is asked here, at first use: the worker cannot ask it.
  const persisted = options.journal ? await reportStorage(options.onStorage) : null;
  const journal = options.journal
    ? { owner: options.journal.owner, bytesMax: options.journal.bytesMax ?? null, ageMaxMs: options.journal.ageMaxMs ?? null, name: options.journal.name, reportLost: options.journal.reportLost !== false }
    : false;
  const key = options.journal?.key ? await options.journal.key() : null;
  // One shared worker per profile; where there is none (Chrome on Android), a dedicated worker per
  // tab, the speaker and microphone kept single by Web Locks. The name carries the journal's
  // schema, so workers of two schemas never share one journal.
  const port = startWorker(options.workerUrl);
  const quota = options.quota ? { softRatio: options.quota.softRatio, softBytes: options.quota.softBytes, hardBytes: options.quota.hardBytes, everyMs: options.quota.everyMs } : undefined;
  const nadi = { stats: options.nadi?.stats === true, traceparent: options.nadi?.traceparent === true };
  const config = { url: options.url, transport: options.transport, cutting: options.cutting, detector: options.detector, journal, key, persisted, quota, speakerSilentMs: options.speakerSilentMs, nadi, handOver: options.handOver !== false,
    // The bridge settings for older hubs, and Ison's buffer mark: every documented option reaches the worker.
    segmentMarks: options.segmentMarks !== false, discardRanges: options.discardRanges !== false, shedPreviewsAtBuffers: options.shedPreviewsAtBuffers,
    sankshep: sankshepData(options.sankshep) };
  const door = new Door(port, options, config);
  port.start?.();
  await door.join();
  // Nadi: this page's long tasks and heap go into the stats of the dictation it speaks into.
  if (nadi.stats) {
    const page = watchPage();
    setInterval(() => door.call({ t: "pageStats", ...page.take() }).catch(() => {}), STATS_EVERY_MS);
  }
  // A page frozen in the back/forward cache must not keep the speaker: it leaves as it is hidden
  // and joins again, with its dictations, when it is shown.
  globalThis.addEventListener?.("pagehide", () => door.hide());
  globalThis.addEventListener?.("pageshow", (event) => {
    if (event.persisted) door.join().catch(() => {});
  });
  return door.api();
}

/**
 * The shared worker's port, or a dedicated worker where there is no SharedWorker. The default URL
 * is written out inside each `new SharedWorker` and `new Worker`, with literal options: that is
 * where Vite and webpack 5 find a worker to bundle (its imports included) and emit as a file of
 * its own. Nothing here is inline or a blob or data URL, so `worker-src 'self'` lets it run. The
 * name stays the same across deploys and builds; it changes only with the journal's schema.
 */
function startWorker(workerUrl) {
  const shared = typeof SharedWorker === "function";
  if (workerUrl != null) return shared ? new SharedWorker(workerUrl, { type: "module", name: "symlab-shruti-v1" }).port : new Worker(workerUrl, { type: "module" });
  if (shared) return new SharedWorker(new URL("./src/worker.js", import.meta.url), { type: "module", name: "symlab-shruti-v1" }).port;
  return new Worker(new URL("./src/worker.js", import.meta.url), { type: "module" });
}

/** Asks the browser to keep the journal's storage, and says how it stands; resolves with persisted. */
async function reportStorage(onStorage) {
  try {
    const persisted = (await navigator.storage?.persist?.()) ?? false;
    const { usage = 0, quota = 0 } = (await navigator.storage?.estimate?.()) ?? {};
    const risk = !persisted ? "notPersisted" : quota > 0 && usage / quota > 0.8 ? "low" : "none";
    onStorage?.({ risk, persisted, usageBytes: usage, quotaBytes: quota });
    return persisted;
  } catch {
    onStorage?.({ risk: "unknown", persisted: false, usageBytes: 0, quotaBytes: 0 });
    return null;
  }
}

/** Takes a fresh tab lock, held until released (or the tab dies); resolves once it is held. */
async function holdTabLock(tabId) {
  let release;
  await new Promise((granted) => {
    navigator.locks.request(`shruti:v1:tab:${tabId}`, () => {
      granted();
      return new Promise((done) => {
        release = done;
      });
    });
  });
  return () => release();
}

class Door {
  constructor(port, options, config) {
    this.port = port;
    this.options = options;
    this.config = config;
    this.release = null;
    this.req = 0;
    this.replies = new Map();
    this.waits = new Map();
    this.handles = new Map();
    this.listListeners = new Set();
    port.onmessage = ({ data }) => this.from(data);
  }

  /** Joins the worker as a new tab (at start, and when shown again after the cache). */
  async join() {
    const tabId = crypto.randomUUID();
    this.release = await holdTabLock(tabId);
    const ready = this.wait("ready");
    this.port.postMessage({ t: "init", tabId, config: this.config });
    await ready;
    for (const handle of this.handles.values()) {
      const r = await this.call({ t: "attach", dictationId: handle.dictationId, role: handle.role });
      handle.from({ t: "state", state: r.state });
    }
  }

  /** The page is hidden (it may be frozen): its lock goes, so the worker treats it as gone. */
  hide() {
    this.release?.();
    this.release = null;
  }

  wait(t) {
    return new Promise((resolve) => this.waits.set(t, resolve));
  }

  call(message, transfer = []) {
    this.req += 1;
    const req = this.req;
    return new Promise((resolve, reject) => {
      this.replies.set(req, { resolve, reject });
      this.port.postMessage({ ...message, req }, transfer);
    });
  }

  from(m) {
    switch (m.t) {
      case "ready":
        this.waits.get("ready")?.();
        break;
      case "reply": {
        const waiting = this.replies.get(m.req);
        this.replies.delete(m.req);
        if (m.ok) waiting?.resolve(m.value);
        else waiting?.reject(new ShrutiBrowserError(m.error.code, m.error.message, m.error.detail));
        break;
      }
      case "tokenWanted":
        this.token(m);
        break;
      case "goneWanted":
        this.gone(m);
        break;
      case "renamed": {
        const handle = this.handles.get(m.from);
        if (handle) {
          this.handles.delete(m.from);
          handle.dictationId = m.to;
          this.handles.set(m.to, handle);
        }
        break;
      }
      case "state":
      case "message":
      case "level":
      case "mark":
      case "stopCapture":
      case "resumeWanted":
        this.handles.get(m.dictationId)?.from(m);
        break;
      case "dictations":
        for (const listener of this.listListeners) listener(m.list);
        break;
      case "dropped":
        this.options.onDropped?.(m.dropped);
        break;
      case "storage":
        this.options.onStorage?.(m.status);
        break;
      case "journal":
        this.options.onJournal?.(m.event);
        break;
    }
  }

  async token({ ask, dictationId }) {
    let token;
    try {
      token = (await this.options.getToken?.(dictationId ?? undefined))?.token;
    } catch {
      token = undefined;
    }
    this.port.postMessage({ t: "token", ask, token });
  }

  /** The dictation ended before the hub had all its sound: the host names the one in its place. */
  async gone({ ask, dictationId }) {
    let replacement;
    try {
      replacement = await this.options.onGone?.(dictationId);
    } catch {
      replacement = undefined;
    }
    this.port.postMessage({ t: "gone", ask, dictationId: replacement });
  }

  handle(dictationId, role, state, speakers) {
    const handle = new Handle(this, dictationId, role, state, speakers);
    this.handles.set(dictationId, handle);
    return handle;
  }

  api() {
    return {
      open: async (profile, role, o = {}) => {
        const r = await this.call({ t: "open", profile, role, onBehalfOf: o.onBehalfOf });
        return this.handle(r.dictationId, r.role, r.state);
      },
      attach: async (dictationId, role, o = {}) => {
        const r = await this.call({ t: "attach", dictationId, role, onBehalfOf: o.onBehalfOf });
        return this.handle(r.dictationId, r.role, r.state, r.speakers);
      },
      kept: (o = {}) => this.call({ t: "kept", owner: o.owner }),
      purge: (dictationId) => this.call({ t: "purge", dictationId }),
      purgeOwner: (owner) => this.call({ t: "purgeOwner", owner }),
      signOut: (o = {}) => this.call({ t: "signOut", discard: o.discard === true }),
      rotateKey: () => this.call({ t: "rotateKey" }),
      storageState: () => this.call({ t: "storageState" }),
      dictations: () => this.call({ t: "dictations" }),
      onDictations: (listener) => {
        this.listListeners.add(listener);
        return () => this.listListeners.delete(listener);
      },
      stats: () => this.call({ t: "stats" }),
      close: async () => {
        for (const id of this.handles.keys()) await this.call({ t: "leave", dictationId: id }).catch(() => {});
        if (typeof this.port.close === "function") {
          // A shared worker's port: the worker goes on for the other tabs.
          this.port.close();
          return;
        }
        // A dedicated worker (no SharedWorker here) dies with this page: it first sends what it
        // kept (bounded), so little is left on the device for the next worker to send.
        await this.call({ t: "drain" }).catch(() => {});
        this.port.terminate?.();
      },
    };
  }
}

class Handle {
  constructor(door, dictationId, role, state, speakers = []) {
    this.door = door;
    this.dictationId = dictationId;
    this.role = role;
    this.current = state;
    this.listeners = {
      state: new Set(),
      message: new Set(),
      level: new Set(),
      resume: new Set(),
      stop: new Set(),
      mark: new Set(),
      speakers: new Set(),
    };
    /** The last speakers of each part this tab knows (the worker's, when it attached), by part. */
    this.kept = new Map((Array.isArray(speakers) ? speakers : []).map((each) => [each.part, each]));
    /** The page's own stop for each capture it handed over (`speak(sink, { stop })`), by id. */
    this.captures = new Map();
    this.nextCapture = 1;
  }

  from(m) {
    if (m.t === "state") {
      this.current = m.state;
      for (const l of this.listeners.state) l(m.state);
    } else if (m.t === "message") {
      for (const l of this.listeners.message) l(m.message);
      if (m.message?.kind === "speakers" && Number.isSafeInteger(m.message.speakers?.part)) {
        this.kept.set(m.message.speakers.part, m.message.speakers);
        for (const l of this.listeners.speakers) l(m.message.speakers);
      }
    } else if (m.t === "level") for (const l of this.listeners.level) l(m.level, m.voiced);
    else if (m.t === "mark") for (const l of this.listeners.mark) l(m.mark);
    else if (m.t === "resumeWanted") for (const l of this.listeners.resume) l();
    else if (m.t === "stopCapture") {
      // The worker stopped taking this tab's sound (replaced, paused, gone): stop the capture
      // here at once, so the microphone is let go and Ison never waits on a sink that left.
      const stop = this.captures.get(m.captureId);
      this.captures.delete(m.captureId);
      try {
        stop?.();
      } catch {
        // the capture had already ended
      }
      for (const l of this.listeners.stop) l(m.why);
    }
  }

  on(kind, listener) {
    this.listeners[kind].add(listener);
    return () => this.listeners[kind].delete(listener);
  }

  state() {
    return this.current;
  }
  onState(l) {
    return this.on("state", l);
  }
  onMessage(l) {
    return this.on("message", l);
  }
  onLevel(l) {
    return this.on("level", l);
  }
  /**
   * Who spoke each part's words (`[kantha]` on the hub): the `speakers` of a part, after its
   * phrase, later or not at all, never holding the phrase back.
   */
  onSpeakers(l) {
    return this.on("speakers", l);
  }
  /** The last speakers of each part this tab knows, by part. */
  speakers() {
    return [...this.kept.values()].sort((a, b) => a.part - b.part);
  }
  /**
   * Ison's marks of the speaking capture (Ison 1.4 on): deviceChange, micLost, gap, processing,
   * processingForced and hints (clipping, tooQuiet, noWakeLock), as Ison sent them.
   */
  onCaptureMark(l) {
    return this.on("mark", l);
  }
  /** Another tab pressed "go on": this tab, the one that captures, should start its microphone. */
  onResumeWanted(l) {
    return this.on("resume", l);
  }
  speak(sink, options = {}) {
    return this.handOver(sink, options, false);
  }
  takeOver(sink, options = {}) {
    return this.handOver(sink, options, true);
  }
  /** Hands a capture's port to the worker; its own stop is kept by its id, never another's. */
  handOver(sink, options, steal) {
    const captureId = this.nextCapture++;
    if (options.stop) this.captures.set(captureId, options.stop);
    return this.door
      .call({ t: "speak", dictationId: this.dictationId, port: sink, steal, source: options.source, captureId }, [sink])
      .catch((error) => {
        this.captures.delete(captureId);
        throw error;
      });
  }
  /** The worker stopped taking this tab's sound; `why`: replaced, paused, gone, failed, stopped. */
  onCaptureStopped(l) {
    return this.on("stop", l);
  }
  /** A host label from now on: the open part is cut, and the parts after it carry the label. */
  label(label) {
    return this.door.call({ t: "label", dictationId: this.dictationId, label });
  }
  stopSpeaking() {
    return this.door.call({ t: "stopSpeaking", dictationId: this.dictationId });
  }
  pause() {
    return this.door.call({ t: "pause", dictationId: this.dictationId });
  }
  unpause() {
    return this.door.call({ t: "unpause", dictationId: this.dictationId });
  }
  send(command) {
    return this.door.call({ t: "send", dictationId: this.dictationId, command });
  }
  synced() {
    return this.door.call({ t: "synced", dictationId: this.dictationId });
  }
  micFailed(code) {
    this.door.port.postMessage({ t: "micFailed", req: 0, dictationId: this.dictationId, code });
  }
  feed(pcm) {
    return this.door.call({ t: "feed", dictationId: this.dictationId, pcm }, [pcm.buffer]);
  }
  leave() {
    this.door.handles.delete(this.dictationId);
    return this.door.call({ t: "leave", dictationId: this.dictationId });
  }
}

/** What the browser lets this page do with a microphone, before anyone speaks. */
export async function micReadiness() {
  if (!globalThis.navigator?.mediaDevices?.getUserMedia) return "unavailable";
  try {
    const status = await navigator.permissions.query({ name: "microphone" });
    return status.state === "granted" || status.state === "denied" ? status.state : "prompt";
  } catch {
    return "prompt";
  }
}

/** Decodes a recording (m4a, mp4, ogg, wav …) to mono 16 kHz samples, on the page. */
export async function decodeToPcm16(file) {
  const bytes = await file.arrayBuffer();
  const context = new OfflineAudioContext({ numberOfChannels: 1, length: 1, sampleRate: 16_000 });
  const audio = await context.decodeAudioData(bytes);
  const out = new Int16Array(audio.length);
  const channels = [];
  for (let c = 0; c < audio.numberOfChannels; c++) channels.push(audio.getChannelData(c));
  for (let i = 0; i < audio.length; i++) {
    let sum = 0;
    for (const channel of channels) sum += channel[i];
    const value = Math.max(-1, Math.min(1, sum / channels.length));
    out[i] = Math.round(value * 32767);
  }
  return out;
}
