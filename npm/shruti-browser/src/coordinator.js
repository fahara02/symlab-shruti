// The worker's core: every tab of the browser profile talks to it; it holds one Dictation per
// dictation, the device's one microphone, and the device journal. It knows nothing of the
// browser: SharedWorker ports, Web Locks and IndexedDB are given to it (see worker.js), so it runs
// the same under tests.

import { Dictation, coded } from "./dictation.js";
import { watchHeld } from "./handover.js";

const TOKEN_WAIT_MS = 10_000;
/** The longest a refused capture port stays open waiting for its end. */
const REFUSED_PORT_BACKSTOP_MS = 6_000;
/** The longest a leaving tab waits for its dictation's sends to be answered. */
const SETTLE_MAX_MS = 1_500;
/**
 * The live-capture watch (see checkLive): how often it looks, how long a flowing capture may go
 * without a frame before its tab counts as gone, and how late a look may come before the worker
 * itself counts as stalled. Ison sends a frame every 10 or 20 ms, so 250 ms is a dozen frames or more; a look
 * every 50 ms keeps the whole within the 0.5 s budget.
 */
export const LIVE_CHECK_EVERY_MS = 50;
export const LIVE_SILENT_MS = 250;
const LIVE_LATE_MS = 200;

/** Resolves once `d` has nothing queued or out to the hub, or after SETTLE_MAX_MS. */
async function settled(d) {
  const until = Date.now() + SETTLE_MAX_MS;
  while ((d.outbox.length > 0 || d.out > 0) && d.link === "open" && Date.now() < until) await new Promise((resolve) => setTimeout(resolve, 20));
}

export class Coordinator {
  /**
   * `env`: { connect, url, transport, cutting, detector, journal (Journal | null),
   * micLock(steal) → Promise<release>, tabGone(tabId) → Promise<void>, consume(port, onEvent) →
   * stop, now() }.
   */
  constructor(env) {
    this.env = env;
    this.tabs = new Map(); // tabId -> { post(message) }
    this.dictations = new Map(); // dictationId -> Dictation
    this.mics = new Map(); // source ("mic", "mic:<device>", "remote") -> the Dictation that holds it
    this.tokenAsks = new Map();
    this.ask = 0;
    this.stats = { partsSent: 0, partsResent: 0, partsDropped: 0, reconnects: 0, previewsShed: 0, lastAckAtMs: null };
    this.speakerSilentMs = env.speakerSilentMs ?? 3_000;
    this.heartbeat = env.every?.(1_000, () => this.checkSpeakers()) ?? null;
    this.liveSilentMs = env.liveSilentMs ?? LIVE_SILENT_MS;
    this.lastLiveCheck = null;
    this.liveWatch = env.every?.(LIVE_CHECK_EVERY_MS, () => this.checkLive()) ?? null;
    /** Journal events told before any tab joined: the first tab hears them. */
    this.journalBacklog = [];
    this.useJournal(env.journal ?? null);
    if (env.quota) {
      env.quota.onEvent = (event) => this.quotaChanged(event);
      this.quotaTimer = env.every?.(env.quotaEveryMs ?? 30_000, () => env.quota.refresh()) ?? null;
    }
  }

  /**
   * The device journal from now on (another person signed in): its lost keys and evictions are
   * told to the app, and what it writes and frees is counted against the quota.
   */
  useJournal(journal) {
    this.env.journal = journal;
    if (!journal) return;
    const told = { keyLost: journal.onKeyLost, evicted: journal.onEvicted, wrote: journal.onWrote, freed: journal.onFreed };
    journal.onKeyLost = (report) => {
      told.keyLost?.(report);
      this.journalEvent({ kind: "keyLost", ...report });
      // The hub hears of it too, through the dictation's speaker session when there is one.
      for (const d of this.dictations.values()) if (d.id === report.dictationId) d.reportLost().catch(() => {});
    };
    journal.onEvicted = (report) => {
      told.evicted?.(report);
      this.journalEvent({ kind: "evicted", ...report });
    };
    journal.onWrote = (bytes) => {
      told.wrote?.(bytes);
      this.env.quota?.wrote(bytes);
    };
    journal.onFreed = (bytes) => {
      told.freed?.(bytes);
      this.env.quota?.freed(bytes);
    };
  }

  /** Tells every tab of a journal event (`keyLost`, `evicted`, quota states), or keeps it for the first. */
  journalEvent(event) {
    if (this.tabs.size === 0) {
      this.journalBacklog.push(event);
      return;
    }
    for (const tabId of this.tabs.keys()) this.post(tabId, { t: "journal", event });
  }

  /**
   * The quota's state changed. At the hard cap every capture pauses at its exact sample (nothing
   * dropped); once room is free again the paused recordings may go on.
   */
  quotaChanged(event) {
    this.journalEvent(event);
    if (event.kind === "quotaFull") {
      for (const d of this.dictations.values()) d.quotaPause().catch(() => {});
    } else if (event.was === "quotaFull") {
      for (const d of this.dictations.values()) d.quotaResume();
    }
  }

  /** The heartbeat: each speaker's sound must keep coming. */
  async checkSpeakers() {
    for (const d of this.dictations.values()) await d.checkSpeaker(this.speakerSilentMs);
  }

  /**
   * The live-capture watch: a speaker tab whose capture flows (frames came, no `micLost` or
   * stopped audio context since) but sent no frame for `liveSilentMs` is gone, as if its lock
   * had come free: its tab can die without letting its locks go (a renderer frozen, or crashed
   * through DevTools), and the heartbeat alone would take 3 s. The frames come from Ison's
   * AudioWorklet through its own worker straight to this one, never through the page's main
   * thread: a busy or hidden page, or one whose timers the browser clamps in the background,
   * still sends them. A look that comes late means this worker stalled (a long task, its own
   * timers clamped, the machine asleep), not the tab: no capture is judged for the heartbeat's
   * span then, so the frames that waited behind the stall can come first.
   */
  async checkLive() {
    const now = this.env.now();
    const late = this.lastLiveCheck !== null && now - this.lastLiveCheck > LIVE_LATE_MS;
    this.lastLiveCheck = now;
    for (const d of [...this.dictations.values()]) {
      if (late) d.liveGrace(now + this.speakerSilentMs);
      else await d.checkLive(now, this.liveSilentMs);
    }
  }

  /** Tells every tab about the device journal's storage (persisted, room, a failed write). */
  storage(status) {
    for (const tabId of this.tabs.keys()) this.post(tabId, { t: "storage", status });
  }

  // ---- tabs ----------------------------------------------------------------------------

  /** A tab connected. `post` sends it a message. */
  addTab(tabId, post) {
    this.tabs.set(tabId, { post });
    for (const event of this.journalBacklog.splice(0)) this.post(tabId, { t: "journal", event });
    this.env.tabGone(tabId).then(() => this.removeTab(tabId));
  }

  /**
   * A tab went (closed, crashed, or hidden into the back/forward cache). Its dictations hear of it
   * while the tab is still known, so the `stopCapture` they send reaches it: a hidden page that
   * comes back must have let its microphone go, not go on capturing into nothing.
   */
  async removeTab(tabId) {
    const tab = this.tabs.get(tabId);
    if (!tab || tab.going) return;
    tab.going = true;
    try {
      for (const dictation of [...this.dictations.values()]) if (dictation.tabs.has(tabId)) await dictation.tabGone(tabId);
    } finally {
      this.tabs.delete(tabId);
    }
    this.listChanged();
  }

  post(tabId, message) {
    try {
      this.tabs.get(tabId)?.post(message);
    } catch {
      // a closed port: the tab's lock tells us it went
    }
  }

  /** A message from a tab; requests are answered with `{ t: "reply", req, ok, value | error }`. */
  async fromTab(tabId, message) {
    if (message.t === "token" || message.t === "gone") {
      this.tokenAsks.get(message.ask)?.(message);
      this.tokenAsks.delete(message.ask);
      return;
    }
    try {
      const value = await this.request(tabId, message);
      this.post(tabId, { t: "reply", req: message.req, ok: true, value });
    } catch (error) {
      const detail = error?.detail === undefined ? {} : { detail: error.detail };
      this.post(tabId, { t: "reply", req: message.req, ok: false, error: { code: error.code ?? "INVALID_OPTIONS", message: String(error.message ?? error), ...detail } });
    }
  }

  async request(tabId, m) {
    switch (m.t) {
      case "open":
        return this.open(tabId, m.profile, m.role, m.onBehalfOf);
      case "attach":
        return this.attach(tabId, m.dictationId, m.role, m.onBehalfOf);
      case "speak":
        return this.speak(tabId, m);
      case "stopSpeaking":
        return this.speakerOnly(tabId, m.dictationId).stopCapture("stopped");
      case "pause":
        return this.dictation(m.dictationId).pause();
      case "unpause":
        return this.unpause(tabId, m.dictationId);
      case "send":
        return this.sessionOf(m.dictationId).send(m.command);
      case "synced":
        return this.sessionOf(m.dictationId).sync();
      case "leave":
        return this.leave(tabId, m.dictationId);
      case "micFailed": {
        const d = this.dictation(m.dictationId);
        d.micFailed = String(m.code);
        d.changed();
        return null;
      }
      case "feed":
        return this.feed(tabId, m.dictationId, m.pcm);
      case "label":
        return this.speakerOnly(tabId, m.dictationId).label(m.label);
      case "kept":
        return this.env.journal ? this.env.journal.kept(m.owner) : [];
      case "purge":
        return this.journalOrRefuse().purge(m.dictationId, "purged");
      case "purgeOwner":
        return this.journalOrRefuse().purgeOwner(m.owner);
      case "signOut":
        return this.journalOrRefuse().signOut({ discard: m.discard === true });
      case "rotateKey":
        return this.journalOrRefuse().rotateKey();
      case "storageState":
        return this.env.quota ? { state: this.env.quota.state, ...this.env.quota.status() } : null;
      case "dictations":
        return this.listFor(tabId);
      case "stats":
        return this.statsNow();
      case "pageStats":
        // What the speaking page measured (long tasks, heap) goes into its dictations' stats.
        for (const d of this.dictations.values()) if (d.capture?.tabId === tabId) d.nadi?.page(m);
        return null;
      case "drain":
        return this.drain();
      default:
        throw coded("INVALID_OPTIONS", `unknown request ${m.t}`);
    }
  }

  /**
   * A tab asks to speak with Ison's capture port. A refused speak (speakerElsewhere,
   * micElsewhere, quotaFull, ended …) never takes the port's sound, but the port is still read:
   * its end is answered as drained at once, so the page's stop() of that capture never waits.
   */
  async speak(tabId, m) {
    let taken = false;
    try {
      const consume = (onEvent) => {
        taken = true;
        return this.env.consume(m.port, onEvent);
      };
      // Sankshep asks Ison's capture worker to encode a part over the same port.
      consume.request = (message, transfer) => m.port.postMessage(message, transfer);
      return await this.dictation(m.dictationId).speak(tabId, consume, m.steal === true, m.source ?? "mic", m.captureId ?? null);
    } catch (error) {
      if (!taken) this.drainRefused(m.port);
      throw error;
    }
  }

  /** Reads a refused capture port only to answer its end; closed after it, or after a backstop. */
  drainRefused(port) {
    if (!port) return;
    let closed = false;
    let close = () => {};
    const closeNow = () => {
      if (closed) return;
      closed = true;
      try {
        close();
      } catch {
        // already closed
      }
    };
    try {
      close = this.env.consume(port, (event) => {
        if (event?.type === "end" || event?.type === "error") setTimeout(closeNow, 0);
      });
    } catch {
      return;
    }
    setTimeout(closeNow, REFUSED_PORT_BACKSTOP_MS).unref?.();
  }

  // ---- dictations ----------------------------------------------------------------------

  dictation(id) {
    const d = this.dictations.get(id);
    if (!d) throw coded("ended", "no such dictation in this browser");
    return d;
  }

  sessionOf(id) {
    const d = this.dictation(id);
    if (!d.session || d.ended) throw coded("ended", "the dictation has no session");
    return d.session;
  }

  speakerOnly(tabId, id) {
    const d = this.dictation(id);
    if ((d.capture ?? d.stalled)?.tabId !== tabId) throw coded("notSpeaker", "this tab is not speaking");
    return d;
  }

  journalOrRefuse() {
    if (!this.env.journal) throw coded("INVALID_OPTIONS", "no device journal");
    return this.env.journal;
  }

  dictationEnv() {
    return {
      ...this.env,
      stats: this.stats,
      post: (tabId, message) => this.post(tabId, message),
      token: (id) => this.token(id),
      gone: (id) => this.askTabs("goneWanted", id, "dictationId"),
      renamed: (oldId, newId, d) => {
        this.dictations.delete(oldId);
        this.dictations.set(newId, d);
        for (const tabId of d.tabs.keys()) this.post(tabId, { t: "renamed", from: oldId, to: newId });
      },
      holdMic: (d, steal, source, lost) => this.holdMic(d, steal, source, lost),
      // Another worker's speaker lock: watched once a worker holds it (free is not gone).
      watchSpeaker: this.env.watchSpeaker ? (id) => watchHeld(this.env, id, () => this.watching(id)) : undefined,
      micHolder: () => this.mic,
      onChange: () => this.listChanged(),
    };
  }

  /** True while a dictation still waits to hear that another worker's speaker went. */
  watching(id) {
    const d = this.dictations.get(id);
    return Boolean(d && !d.ended && !d.capture && d.tabs.size > 0);
  }

  async attach(tabId, dictationId, role, onBehalfOf) {
    let d = this.dictations.get(dictationId);
    if (!d || d.ended) {
      d = new Dictation(this.dictationEnv(), dictationId);
      this.dictations.set(dictationId, d);
    }
    d.tabs.set(tabId, { role, replaced: false });
    await d.ensureSession(onBehalfOf ? { kind: "attach", dictationId, role, receivedSeq: 0, onBehalfOf } : undefined);
    // With a worker per tab, another tab may already speak into it: its speaker lock says so.
    if (role === "speaker" && !d.capture && (await this.env.speakerHeld?.(dictationId))) d.watchForSpeakerGone();
    d.changed();
    return { dictationId, role, state: d.stateFor(tabId), speakers: d.keptSpeakers() };
  }

  async open(tabId, profile, role, onBehalfOf) {
    const d = new Dictation(this.dictationEnv(), null);
    d.tabs.set(tabId, { role, replaced: false });
    await d.ensureSession({ kind: "open", profile, role, ...(onBehalfOf ? { onBehalfOf } : {}) });
    this.dictations.set(d.id, d);
    d.changed();
    return { dictationId: d.id, role, state: d.stateFor(tabId) };
  }

  async leave(tabId, id) {
    const d = this.dictations.get(id);
    if (!d) return null;
    await d.tabGone(tabId);
    // The last tab of it leaves: what is on its way to the hub goes first (bounded), so a
    // worker that dies with its page (no SharedWorker) leaves as little as it can behind.
    if (d.tabs.size === 0) await settled(d);
    if (d.tabs.size === 0 && this.dictations.get(id) === d) {
      d.session?.close().catch(() => {});
      this.dictations.delete(id);
    }
    this.listChanged();
    return null;
  }

  /** Waits (bounded) until every dictation here has sent what it queued and heard the answers. */
  async drain() {
    await Promise.all([...this.dictations.values()].map((d) => settled(d)));
    return null;
  }

  async unpause(tabId, id) {
    const d = this.dictation(id);
    if (d.speakerTab !== null && d.speakerTab !== tabId) {
      // The capturing tab must start its microphone again: it is asked.
      this.post(d.speakerTab, { t: "resumeWanted", dictationId: id });
      return null;
    }
    if (d.paused) {
      d.enqueue((s) => s.send({ kind: "unpause" }));
      d.paused = null;
      d.speakerGone = null;
      d.changed();
    }
    return null;
  }

  /** A whole recording sent like live sound; needs the speaker. */
  async feed(tabId, id, pcm) {
    const d = this.dictation(id);
    let frames = null;
    d.feeding = true;
    await d.speak(tabId, (onEvent) => {
      frames = onEvent;
      return () => {};
    }, false);
    const frame = 320;
    for (let at = 0; at < pcm.length && d.capture; at += frame) {
      const piece = pcm.subarray(at, at + frame);
      frames({ type: "frame", pcm: piece.slice().buffer, samples: piece.length });
      if (at % (frame * 50) === 0) await new Promise((resolve) => setTimeout(resolve, 0));
    }
    await d.stopCapture("stopped");
    d.feeding = false;
    return null;
  }

  // ---- the microphone ------------------------------------------------------------------

  /**
   * A capture source of the device (the microphone, or a remote track beside it) for dictation
   * `d`. Held by another dictation: refused, unless `steal`, which pauses that one at its exact
   * sample. A Web Lock per source guards other workers and tabs too; if another takes it, this
   * one's capture stops (`lost`).
   */
  async holdMic(d, steal, source = "mic", lost = () => {}) {
    const holder = this.mics.get(source);
    // A dictation whose capture stalled (soft gone, already paused) gives the microphone up at
    // once: its tab may be dead with its lock held, and the next speaker must not wait for it.
    const freed = holder && holder !== d && holder.stalled && !holder.capture;
    if (freed) await holder.finishStalled("gone");
    else if (holder && holder !== d) {
      if (!steal) throw coded("micElsewhere", "the microphone is with another dictation");
      await holder.pause();
    }
    let release;
    try {
      release = await this.micLockSoon(steal, source, lost, freed);
    } catch {
      throw coded("micElsewhere", "the microphone is held elsewhere on this device");
    }
    this.mics.set(source, d);
    for (const other of this.dictations.values()) if (other !== d) other.changed();
    return () => {
      if (this.mics.get(source) === d) this.mics.delete(source);
      release();
      for (const other of this.dictations.values()) if (other !== d) other.changed();
    };
  }

  /**
   * The source's Web Lock. Just let go by a stalled dictation (`freed`), it may take a moment to
   * come free: asked again a few times, bounded.
   */
  async micLockSoon(steal, source, lost, freed) {
    for (let tries = freed ? 5 : 1; ; tries -= 1) {
      try {
        return await this.env.micLock(steal, source, lost);
      } catch (error) {
        if (tries <= 1) throw error;
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
    }
  }

  /** The dictation holding the device's main microphone, if any. */
  get mic() {
    return this.mics.get("mic") ?? null;
  }

  // ---- tokens --------------------------------------------------------------------------

  /** Asks a tab (the first that answers) for a token for this dictation. */
  token(dictationId) {
    return this.askTabs("tokenWanted", dictationId, "token");
  }

  /** Asks the tabs a question for the host (`tokenWanted`, `goneWanted`); the first answer wins. */
  askTabs(question, dictationId, field) {
    if (this.tabs.size === 0) return Promise.resolve(undefined);
    this.ask += 1;
    const ask = this.ask;
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.tokenAsks.delete(ask);
        resolve(undefined);
      }, TOKEN_WAIT_MS);
      this.tokenAsks.set(ask, (answer) => {
        clearTimeout(timer);
        resolve(answer[field] ?? undefined);
      });
      for (const tabId of this.tabs.keys()) this.post(tabId, { t: question, ask, dictationId });
    });
  }

  // ---- lists and counters --------------------------------------------------------------

  listFor(tabId) {
    const list = [];
    for (const d of this.dictations.values()) {
      const tab = d.tabs.get(tabId);
      if (tab) list.push({ dictationId: d.id, role: tab.role, state: d.stateFor(tabId) });
      else list.push({ dictationId: d.id, role: "viewer", state: d.stateFor(tabId) });
    }
    return list;
  }

  listChanged() {
    for (const tabId of this.tabs.keys()) this.post(tabId, { t: "dictations", list: this.listFor(tabId) });
  }

  async statsNow() {
    const kept = this.env.journal ? await this.env.journal.kept() : [];
    return {
      ...this.stats,
      partsKept: kept.reduce((sum, k) => sum + k.parts, 0),
      bytesKept: kept.reduce((sum, k) => sum + k.bytes, 0),
    };
  }
}
