// The worker's core: every tab of the browser profile talks to it; it holds one Dictation per
// dictation, the device's one microphone, and the device journal. It knows nothing of the
// browser: SharedWorker ports, Web Locks and IndexedDB are given to it (see worker.js), so it runs
// the same under tests.

import { Dictation, coded } from "./dictation.js";

const TOKEN_WAIT_MS = 10_000;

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
  }

  /** The heartbeat: each speaker's sound must keep coming. */
  async checkSpeakers() {
    for (const d of this.dictations.values()) await d.checkSpeaker(this.speakerSilentMs);
  }

  /** Tells every tab about the device journal's storage (persisted, room, a failed write). */
  storage(status) {
    for (const tabId of this.tabs.keys()) this.post(tabId, { t: "storage", status });
  }

  // ---- tabs ----------------------------------------------------------------------------

  /** A tab connected. `post` sends it a message. */
  addTab(tabId, post) {
    this.tabs.set(tabId, { post });
    this.env.tabGone(tabId).then(() => this.removeTab(tabId));
  }

  async removeTab(tabId) {
    if (!this.tabs.has(tabId)) return;
    this.tabs.delete(tabId);
    for (const dictation of this.dictations.values()) if (dictation.tabs.has(tabId)) await dictation.tabGone(tabId);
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
      this.post(tabId, { t: "reply", req: message.req, ok: false, error: { code: error.code ?? "INVALID_OPTIONS", message: String(error.message ?? error) } });
    }
  }

  async request(tabId, m) {
    switch (m.t) {
      case "open":
        return this.open(tabId, m.profile, m.role, m.onBehalfOf);
      case "attach":
        return this.attach(tabId, m.dictationId, m.role, m.onBehalfOf);
      case "speak":
        return this.dictation(m.dictationId).speak(tabId, (onEvent) => this.env.consume(m.port, onEvent), m.steal === true, m.source ?? "mic", m.captureId ?? null);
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
      case "dictations":
        return this.listFor(tabId);
      case "stats":
        return this.statsNow();
      default:
        throw coded("INVALID_OPTIONS", `unknown request ${m.t}`);
    }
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
    if (d.capture?.tabId !== tabId) throw coded("notSpeaker", "this tab is not speaking");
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
      micHolder: () => this.mic,
      onChange: () => this.listChanged(),
    };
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
    return { dictationId, role, state: d.stateFor(tabId) };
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
    if (d.tabs.size === 0) {
      d.session?.close().catch(() => {});
      this.dictations.delete(id);
    }
    this.listChanged();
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
    if (holder && holder !== d) {
      if (!steal) throw coded("micElsewhere", "the microphone is with another dictation");
      await holder.pause();
    }
    let release;
    try {
      release = await this.env.micLock(steal, source, lost);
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
