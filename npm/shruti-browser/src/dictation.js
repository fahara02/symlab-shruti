// One dictation in the worker: its hub session, the tabs that see it, the capture of the tab
// that speaks, the cutter, and the device journal. Every tab is told its state on every change;
// none is ever left silently doing nothing.

import { Cutter } from "./cut.js";
import { finishedParts } from "./journal.js";

const RANK = { viewer: 0, editor: 1, speaker: 2 };
const SENDS_OUT_MAX = 32;
const LEVEL_EVERY_MS = 100;

export class Dictation {
  /**
   * `env`: { connect, url, transport, cutting, detector, journal (Journal | null), token(id),
   * holdMic(steal) → Promise<release>, now(), post(tabId, message), stats, onChange() }.
   */
  constructor(env, dictationId) {
    this.env = env;
    this.id = dictationId;
    this.tabs = new Map(); // tabId -> { role, replaced }
    this.session = null;
    this.sessionRole = null;
    this.link = "connecting"; // connecting | open | offline | ended
    this.ended = null; // { reason, detail }
    this.speakerTab = null;
    this.capture = null; // { tabId, stop, cutter, part, release }
    this.paused = null; // { part, offset }
    this.speakerGone = null;
    this.micFailed = null;
    this.heardAtMs = null;
    this.nextPart = 0;
    this.nextStart = 0;
    this.outbox = [];
    this.out = 0;
    this.lastLevelAt = 0;
  }

  // ---- the hub session ------------------------------------------------------------------

  wantedRole() {
    let best = null;
    for (const { role } of this.tabs.values()) if (best === null || RANK[role] > RANK[best]) best = role;
    return best;
  }

  /** Opens or raises the hub session to the highest role a tab asks for. */
  async ensureSession(hello, takeOver = false) {
    const role = this.wantedRole();
    if (this.session && RANK[this.sessionRole] >= RANK[role] && !takeOver) return;
    const previous = this.session;
    const receivedSeq = previous?.lastSeq ?? 0;
    this.session = null;
    previous?.close().catch(() => {});
    const { env } = this;
    this.sessionRole = role;
    this.link = "connecting";
    this.changed();
    const opening = hello ?? { kind: "attach", dictationId: this.id, role, receivedSeq, ...(takeOver ? { takeOver: true } : {}), ...(previous?.lease ? { lease: previous.lease } : {}) };
    const session = await env.connect({
      url: env.url,
      transport: env.transport,
      hello: { ...opening, role },
      token: () => env.token(this.id ?? undefined),
      onMessage: (message) => this.fromHub(message),
      onState: (state) => this.linkState(state),
    });
    this.session = session;
    if (this.id === null) this.id = session.dictationId;
  }

  linkState(state) {
    if (this.ended) return;
    const was = this.link;
    if (state === "open") this.link = "open";
    else if (state === "reconnecting") this.link = "offline";
    else if (state === "connecting" && was !== "offline") this.link = "connecting";
    if (was === "offline" && this.link === "open" && this.sessionRole === "speaker") {
      this.env.stats.reconnects += 1;
      this.replayAll().catch(() => {});
    }
    this.changed();
  }

  fromHub(message) {
    for (const tabId of this.tabs.keys()) this.env.post(tabId, { t: "message", dictationId: this.id, message });
    switch (message.kind) {
      case "welcome":
        if (Number.isSafeInteger(message.nextPart)) this.learnNext(message.nextPart, message.nextPartStart ?? 0);
        break;
      case "event":
        this.fromEvent(message.event);
        break;
      case "note":
        if (message.note?.kind === "sendAgainFrom") this.replay(message.note.part, message.note.offset).catch(() => {});
        break;
      case "refusal":
        this.refused(message.refusal?.kind).catch(() => {});
        break;
      case "closed":
        this.fromClosed(message);
        break;
    }
  }

  fromEvent(event) {
    const done = finishedParts(event);
    if (done.length > 0) {
      this.env.journal?.finished(this.id, done).catch(() => {});
      const ends = { phrase: event.phrase, notHeard: event.notHeard }[event.kind];
      const last = Math.max(...done);
      this.learnNext(last + 1, ends ? ends.start + ends.length : this.nextStart);
    }
  }

  /** The next part and where it starts, learned from the hub; never moves backwards. */
  learnNext(part, start) {
    if (this.capture) return;
    if (part > this.nextPart) this.nextPart = part;
    if (start > this.nextStart) this.nextStart = start;
  }

  fromClosed({ reason, detail }) {
    if (reason === "replaced") {
      // Another device took the speaker: this browser's capture stops.
      if (this.speakerTab !== null) this.tabs.get(this.speakerTab).replaced = true;
      this.stopCapture("replaced").catch(() => {});
    } else if (reason === "revoked") this.end("revoked", detail);
    else if (reason === "expired") this.refused("gone").catch(() => {});
    else if (reason === "journalFailed") this.end("journalFailed", detail);
  }

  /**
   * A hello refused. Kept sound is deleted only on an explicit revoke: `gone` (ended after its
   * resume time with no tab) moves it to a dictation the host makes for the same target; a
   * refusal that a fresh token may pass is tried once more; any other ends the dictation and
   * keeps its sound until its age (reported).
   */
  async refused(kind) {
    if (this.ended || this.rehoming) return;
    if (kind === "gone") return this.rehome();
    if (kind === "speakerPresent") {
      // Another device speaks: this browser views until "use it here".
      this.hubSpeakerElsewhere = true;
      this.changed();
      return;
    }
    if (kind === "notAllowed" && !this.retried) {
      this.retried = true;
      this.session = null;
      return this.ensureSession();
    }
    this.end("refused", kind);
  }

  /** Asks the host for the dictation that takes this one's place, and sends the kept sound there. */
  async rehome() {
    this.rehoming = true;
    const oldId = this.id;
    const newId = await this.env.gone(oldId);
    if (typeof newId !== "string" || newId === "") {
      this.rehoming = false;
      this.end("gone", "no dictation in its place");
      return;
    }
    const moved = (await this.env.journal?.rehome(oldId, newId)) ?? { partShift: 0, startShift: 0 };
    this.nextPart = Math.max(0, this.nextPart - moved.partShift);
    this.nextStart = Math.max(0, this.nextStart - moved.startShift);
    if (this.capture) {
      this.capture.part = Math.max(0, this.capture.part - moved.partShift);
      this.capture.cutter.partStart = Math.max(0, this.capture.cutter.partStart - moved.startShift);
    }
    this.id = newId;
    this.env.renamed?.(oldId, newId, this);
    this.session = null;
    this.rehoming = false;
    await this.ensureSession({ kind: "attach", dictationId: newId, role: this.wantedRole(), receivedSeq: 0 });
    await this.replayAll();
    this.changed();
  }

  end(reason, detail) {
    if (this.ended) return;
    this.ended = { reason, detail };
    this.link = "ended";
    this.stopCapture("ended").catch(() => {});
    // Only an explicit revoke deletes the device's kept sound.
    if (reason === "revoked") this.env.journal?.purge(this.id, reason).catch(() => {});
    this.session?.close().catch(() => {});
    this.changed();
  }

  // ---- sending -------------------------------------------------------------------------

  /** Queues a send to the hub; at most SENDS_OUT_MAX out at once, in order. */
  enqueue(send) {
    this.outbox.push(send);
    this.pump();
  }

  pump() {
    while (this.out < SENDS_OUT_MAX && this.outbox.length > 0 && this.session && this.link === "open") {
      const send = this.outbox.shift();
      this.out += 1;
      send(this.session)
        .then((answer) => this.answered(answer))
        .catch(() => {
          // Disconnected: the journal has it, and the replay after the reconnect sends it.
        })
        .finally(() => {
          this.out -= 1;
          this.pump();
        });
    }
    if (this.link !== "open") this.outbox.length = 0;
  }

  answered(answer) {
    const refused = answer?.refused ?? answer;
    if (refused?.kind === "gap" && Number.isSafeInteger(refused.expected) && Number.isSafeInteger(answer.part)) {
      this.replay(answer.part, refused.expected).catch(() => {});
    }
  }

  sound(part, partStart, offset, pcm) {
    this.env.stats.partsSentSamples = (this.env.stats.partsSentSamples ?? 0) + pcm.length;
    const kept = this.env.journal?.sound(this.id, part, partStart, offset, pcm);
    this.enqueue((session) => session.sound({ part, partStart, offset, pcm }).then((a) => ({ ...a, part })));
    return kept;
  }

  /** A part is complete; `mark`: what is said about it (`label`, `saidAtMs`), when known. */
  async cut(part, partStart, length, voiced, mark = {}) {
    const kept = this.env.journal?.cut(this.id, part, partStart, length, voiced, mark);
    this.env.stats.partsSent += 1;
    this.enqueue((session) => session.send(cutCommand(part, partStart, length, voiced, mark)));
    await kept;
  }

  /** Sends again what the journal keeps from this part and offset on. */
  async replay(part, offset) {
    const journal = this.env.journal;
    if (!journal) return;
    await journal.flushAll?.(this.id);
    for (const row of await journal.from(this.id, part, offset)) {
      this.env.stats.partsResent += row.kind === "cut" ? 1 : 0;
      if (row.kind === "cut") this.enqueue((s) => s.send(cutCommand(row.part, row.partStart, row.length, row.voiced, row.mark)));
      else this.enqueue((s) => s.sound({ part: row.part, partStart: row.partStart, offset: row.offset, pcm: row.pcm }).then((a) => ({ ...a, part: row.part })));
    }
  }

  /** After a reconnect: everything kept, from the first part not finished. */
  replayAll() {
    return this.replay(0, 0);
  }

  // ---- speaking ------------------------------------------------------------------------

  /**
   * Starts taking sound from `consume(onEvent) → stop` for tab `tabId`. `steal`: take the speaker
   * from another tab of this dictation.
   */
  async speak(tabId, consume, steal, source = "mic") {
    if (this.ended) throw coded("ended", "the dictation ended");
    if (this.tabs.get(tabId)?.role !== "speaker") throw coded("notSpeaker", "this tab is not the speaker");
    if (this.capture && this.capture.tabId !== tabId) {
      if (!steal) throw coded("speakerElsewhere", "another tab speaks");
      this.tabs.get(this.capture.tabId).replaced = true;
      await this.stopCapture("replaced");
    }
    if (this.capture) return;
    // The hub refused this browser the speaker (another device has it): "use it here" asks the
    // hub to take it over explicitly.
    if (steal && this.hubSpeakerElsewhere) {
      this.hubSpeakerElsewhere = false;
      await this.ensureSession(undefined, true);
    }
    // Another tab's worker (no SharedWorker), or another worker after a deploy, may speak here:
    // the speaker is a Web Lock too. If it is taken from us, this capture stops as replaced.
    const releaseSpeaker = this.env.speakerLock ? await this.env.speakerLock(this.id, steal, () => this.lostLock()) : () => {};
    let releaseMic;
    try {
      releaseMic = await this.env.holdMic(this, steal, source, () => this.lostLock());
    } catch (error) {
      releaseSpeaker();
      throw error;
    }
    const release = () => {
      releaseMic();
      releaseSpeaker();
    };
    if (this.paused) {
      this.enqueue((s) => s.send({ kind: "unpause" }));
      this.paused = null;
    }
    const cutter = new Cutter(this.env.cutting, this.env.detector, 16_000, this.nextStart);
    cutter.onFrame = (voice) => this.level(cutter, voice);
    this.speakerTab = tabId;
    this.speakerGone = null;
    this.tabs.get(tabId).replaced = false;
    this.capture = { tabId, cutter, part: this.nextPart, release, stop: () => {}, lastFrameAt: this.env.now(), live: !this.feeding, label: null, saidAtMs: null };
    this.capture.stop = consume((event) => this.fromCapture(event));
    this.changed();
  }

  fromCapture(event) {
    if (!this.capture) return;
    if (event.type === "frame") {
      this.capture.lastFrameAt = this.env.now();
      this.take(new Int16Array(event.pcm, 0, event.samples).slice());
    }
    else if (event.type === "end") this.stopCapture("stopped").catch(() => {});
    else if (event.type === "error") {
      this.micFailed = event.code;
      this.stopCapture("failed").catch(() => {});
    } else if (event.type === "track" && event.state === "ended") this.stopCapture("stopped").catch(() => {});
  }

  /** Takes captured samples: splits them at each cut, keeps and sends them. */
  take(pcm) {
    const capture = this.capture;
    const cutter = capture.cutter;
    const chunkStart = cutter.partStart + cutter.openLength;
    let partStart = cutter.partStart;
    const cuts = cutter.push(pcm);
    let at = 0;
    for (const cut of cuts) {
      const boundary = cut.partStart + cut.length - chunkStart;
      this.partSound(capture, cut.partStart, pcm.subarray(at, boundary));
      at = boundary;
      this.cut(capture.part, cut.partStart, cut.length, cut.voiced, this.markOf(capture)).catch(() => {});
      capture.part += 1;
      capture.sent = 0;
      capture.saidAtMs = null;
      partStart = cut.partStart + cut.length;
    }
    this.partSound(capture, partStart, pcm.subarray(at));
    this.nextPart = capture.part;
  }

  partSound(capture, partStart, pcm) {
    if (pcm.length === 0) return;
    capture.sent ??= 0;
    // When the part's first sample was said: the wall time its first frame reached the worker.
    if (capture.sent === 0 && capture.saidAtMs == null && capture.live) capture.saidAtMs = Date.now();
    this.sound(capture.part, partStart, capture.sent, pcm.slice());
    capture.sent += pcm.length;
  }

  /** What is said about the open part: its label and when it was said. */
  markOf(capture) {
    const mark = {};
    if (capture.label) mark.label = capture.label;
    if (capture.saidAtMs != null) mark.saidAtMs = capture.saidAtMs;
    return mark;
  }

  /**
   * A host label from now on (who speaks, say): the open part is cut where it stands, and the
   * parts after it carry the label. `null` clears it.
   */
  async label(label) {
    const capture = this.capture;
    if (!capture) throw coded("notSpeaker", "nothing is being captured here");
    const last = capture.cutter.end();
    if (last) {
      await this.cut(capture.part, last.partStart, last.length, last.voiced, this.markOf(capture));
      capture.part += 1;
      capture.sent = 0;
      capture.saidAtMs = null;
      this.nextPart = capture.part;
    }
    capture.label = label ?? null;
  }

  level(cutter, voice) {
    const now = this.env.now();
    if (voice) this.heardAtMs = now;
    if (now - this.lastLevelAt < LEVEL_EVERY_MS) return;
    this.lastLevelAt = now;
    const level = Math.min(1, cutter.detector.level / 8_000);
    for (const tabId of this.tabs.keys()) this.env.post(tabId, { t: "level", dictationId: this.id, level, voiced: voice });
  }

  /** Ends the capture: the open part is cut and kept before this resolves. */
  async stopCapture(why) {
    const capture = this.capture;
    if (!capture) return;
    this.capture = null;
    try {
      capture.stop();
    } catch {
      // the port is already closed
    }
    this.env.post(capture.tabId, { t: "stopCapture", dictationId: this.id, why });
    const last = capture.cutter.end();
    let kept = Promise.resolve();
    if (last) {
      kept = this.cut(capture.part, last.partStart, last.length, last.voiced, this.markOf(capture));
      capture.part += 1;
    }
    this.nextPart = capture.part;
    this.nextStart = capture.cutter.partStart;
    capture.release?.();
    if (why !== "paused") this.speakerTab = why === "replaced" ? null : this.speakerTab;
    this.changed();
    await kept;
  }

  /** Pause from any tab: the capture stops at once, then the hub is told. */
  async pause() {
    if (this.paused || this.ended) return;
    const at = { part: this.nextPart, offset: 0 };
    await this.stopCapture("paused");
    this.paused = at;
    this.enqueue((s) => s.send({ kind: "pause" }));
    this.changed();
  }

  /**
   * The heartbeat: a speaker whose sound stopped coming for `silentMs` (a page frozen in the
   * back/forward cache still holds its lock, for instance) is treated as gone.
   */
  checkSpeaker(silentMs) {
    const capture = this.capture;
    if (capture && this.env.now() - capture.lastFrameAt > silentMs) return this.tabGone(capture.tabId, true);
    return Promise.resolve();
  }

  /** Another worker took the speaker or the microphone: this capture stops, its tab replaced. */
  lostLock() {
    if (!this.capture) return;
    const tab = this.tabs.get(this.capture.tabId);
    if (tab) tab.replaced = true;
    this.stopCapture("replaced").catch(() => {});
  }

  /** The speaking tab closed or crashed: pause at the exact sample; any tab may take over. */
  async tabGone(tabId, keepTab = false) {
    const wasSpeaker = this.capture?.tabId === tabId;
    if (!keepTab) this.tabs.delete(tabId);
    if (wasSpeaker) {
      await this.stopCapture("gone");
      this.speakerGone = { part: this.nextPart, offset: 0 };
      this.speakerTab = null;
      this.enqueue((s) => s.send({ kind: "pause" }));
      this.paused = this.speakerGone;
    }
    this.changed();
  }

  // ---- what each tab sees --------------------------------------------------------------

  stateFor(tabId) {
    const tab = this.tabs.get(tabId);
    if (this.ended) return { kind: "ended", reason: this.ended.reason, ...(this.ended.detail ? { detail: this.ended.detail } : {}) };
    if (!tab) return { kind: "ended", reason: "left" };
    if (tab.replaced) return { kind: "replaced" };
    if (this.micFailed && tab.role === "speaker" && !this.capture) return { kind: "micFailed", code: this.micFailed };
    if (this.link === "connecting") return { kind: "connecting", attempt: 0 };
    if (this.capture?.tabId === tabId) {
      if (this.link === "offline") return { kind: "offline", keptParts: this.env.stats.partsKept ?? 0 };
      return { kind: "speaking", part: this.capture.part, offset: this.capture.sent ?? 0, heardAtMs: this.heardAtMs };
    }
    if (this.link === "offline") return { kind: "offline", keptParts: this.env.stats.partsKept ?? 0 };
    if (this.speakerGone) return { kind: "speakerGone", ...this.speakerGone };
    if (this.paused) return { kind: "paused", ...this.paused };
    if (tab.role === "speaker") {
      if (this.capture) return { kind: "speakerElsewhere" };
      const holder = this.env.micHolder?.();
      if (holder && holder !== this) return { kind: "micElsewhere", dictationId: holder.id };
      return { kind: "editing" };
    }
    return { kind: tab.role === "editor" ? "editing" : "viewing" };
  }

  changed() {
    for (const tabId of this.tabs.keys()) this.env.post(tabId, { t: "state", dictationId: this.id, state: this.stateFor(tabId) });
    this.env.onChange?.();
  }
}

export function coded(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

/** A cut command, with its mark's keys only when they are known. */
function cutCommand(part, partStart, length, voiced, mark = {}) {
  const command = { kind: "cut", part, partStart, length, voiced };
  if (typeof mark.label === "string") command.label = mark.label;
  if (Number.isSafeInteger(mark.saidAtMs)) command.saidAtMs = mark.saidAtMs;
  return command;
}
