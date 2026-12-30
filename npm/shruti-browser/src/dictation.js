// One dictation in the worker: its hub session, the tabs that see it, the capture of the tab
// that speaks, the cutter, and the device journal. Every tab is told its state on every change;
// none is ever left silently doing nothing.

import { Cutter } from "./cut.js";
import { finishedParts } from "./journal.js";
import { adopt, catchUp, comeBack, handOver, rejoinAsEditor, speakerSession, takeWriter } from "./handover.js";
import { DeviceStats, STATS_EVERY_MS, mintTraceparent } from "./nadi.js";
import { fromMark, isMark, segmentField } from "./marks.js";
import { CODEC, chooseRows, cutSankshep, enqueueSankshep, fromEncoded, fromSankshepMark, takePartSound } from "./sankshep.js";

const RANK = { viewer: 0, editor: 1, speaker: 2 };
/** Ison's codes that mean the microphone itself cannot be used here. */
const MIC_CODES = new Set(["INVALID_TRACK", "PERMISSION_DENIED", "NOT_ALLOWED", "DEVICE_LOST", "TRACK_ENDED"]);
/** A last part shorter than this (a quarter second) is cut as silence: too short to hold words. */
const TAIL_SAMPLES_MIN = 4_000;
/** The longest Ison's port stays open after this side stopped taking its sound. */
const CLOSE_BACKSTOP_MS = 6_000;
const SENDS_OUT_MAX = 32;
const LEVEL_EVERY_MS = 100;

/** The most parts whose speakers a dictation keeps for tabs that attach later, as the hub does. */
const SPEAKERS_KEPT = 4096;

export class Dictation {
  /**
   * `env`: { connect, url, transport, cutting, detector, journal (Journal | null), token(id),
   * holdMic(steal) → Promise<release>, now(), post(tabId, message), stats, onChange() }.
   */
  constructor(env, dictationId) {
    this.env = env;
    this.id = dictationId;
    this.tabs = new Map(); // tabId -> { role, replaced }
    // The last `speakers` of each part, for a tab that attaches later (at most SPEAKERS_KEPT).
    this.speakers = new Map();
    this.session = null;
    this.sessionRole = null;
    this.link = "connecting"; // connecting | open | offline | ended
    this.ended = null; // { reason, detail }
    this.speakerTab = null;
    this.capture = null; // { tabId, stop, cutter, part, release }
    this.paused = null; // { part, offset }
    this.speakerGone = null;
    /**
     * A capture the live watch found silent: the dictation is paused at its exact sample and the
     * other tabs see speakerGone, but its tab is not told to stop. Its frames coming back first
     * resume it; the heartbeat, a freed lock or another speaker ends it (see stall).
     */
    this.stalled = null;
    this.micFailed = null;
    /** Parts cut and not yet finished by the hub (what `offline` reports as kept). */
    this.pending = new Set();
    this.heardAtMs = null;
    this.nextPart = 0;
    this.nextStart = 0;
    this.outbox = [];
    this.out = 0;
    /** While a resync runs (a replay after a reconnect, a re-home), live sound waits here. */
    this.resyncing = false;
    /** How many resyncs run (one may start inside another): held sound goes once all are done. */
    this.resyncs = 0;
    this.held = [];
    /** Bumped by a re-home: held sound of an earlier generation is renumbered when released. */
    this.generation = 0;
    this.shifts = [];
    this.lastLevelAt = 0;
    /** Nadi: the device's stats (with `nadi.stats`) and the dictation's traceparent (with `nadi.traceparent`). */
    this.nadi = env.nadi?.stats ? new DeviceStats(() => env.now()) : null;
    this.traceparent = env.nadi?.traceparent ? mintTraceparent() : null;
    this.statsTimer = null;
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
    let session;
    // While this connection waits for its welcome (a takeover waits for the speaker it replaces to
    // hand over), nothing else of this worker connects in its place (see adopt in handover.js).
    this.connecting = (this.connecting ?? 0) + 1;
    try {
      session = await this.connectAs(opening, role);
    } catch (problem) {
      const refusal = problem?.refusal?.kind;
      if (refusal === "gone" && role === "speaker" && !this.keptSent && !this.rehoming && (await this.keptHere())) {
        // The dictation ended while this device still keeps its sound (a browser restarted after
        // its resume time): the kept sound moves to the dictation the host makes in its place.
        this.keptSent = true;
        await this.tailOfJournal({ closeOpen: true });
        await this.rehome();
        if (!this.ended) return;
      }
      if (refusal !== "speakerPresent" || role !== "speaker") {
        throw coded(refusal ?? "connectFailed", refusal ? `the hub refused: ${refusal}` : String(problem?.message ?? problem));
      }
      // Another tab or device holds the speaker: this browser joins as an editor and shows
      // speakerElsewhere; "use it here" takes over explicitly.
      this.hubSpeakerElsewhere = true;
      this.sessionRole = "editor";
      session = await this.connectAs(opening, "editor");
    } finally {
      this.connecting -= 1;
    }
    this.session = session;
    if (this.id === null) this.id = session.dictationId;
    if (this.sessionRole === "speaker") {
      this.watchStats();
      this.reportLost().catch(() => {});
      if (!this.keptSent) {
        this.keptSent = true;
        this.sendKept({ closeOpen: !takeOver }).catch(() => {});
      }
    }
  }

  /** True when the device journal keeps rows of this dictation. */
  async keptHere() {
    const journal = this.env.journal;
    if (!journal?.kept || this.id === null) return false;
    return (await journal.kept()).some((k) => k.dictationId === this.id && k.parts > 0);
  }

  /**
   * The first speaker session of this dictation in this worker: what the device journal kept of
   * it (from before a browser restart, a crashed worker) is sent, every unconfirmed row once, and
   * the next part is numbered after it. A part with kept sound but no cut (its capture ended with
   * the worker) is cut where its kept sound ends, unless a capture may still own it (a takeover,
   * another worker holding the speaker).
   */
  async sendKept({ closeOpen = true } = {}) {
    const journal = this.env.journal;
    if (!journal?.tail || this.id === null) return;
    await this.resync(async () => {
      const id = this.id;
      const tail = await this.tailOfJournal({ closeOpen });
      if (!tail || id !== this.id) return;
      await this.replayAll();
      this.changed();
    });
  }

  /**
   * Reads where this dictation stands in the device journal: its kept parts count as pending,
   * the next part is numbered after them, and (`closeOpen`) a part with kept sound and no cut is
   * cut where its kept sound ends, if no capture may still own it. Null when nothing is kept.
   */
  async tailOfJournal({ closeOpen }) {
    const journal = this.env.journal;
    const id = this.id;
    if (!journal?.tail || id === null) return null;
    const tail = await journal.tail(id);
    if (id !== this.id || (tail.parts.length === 0 && tail.open.length === 0 && tail.next.part === 0)) return null;
    if (closeOpen && tail.open.length > 0 && !this.capture && !(await this.env.speakerHeld?.(id))) {
      for (const open of tail.open) {
        if (id !== this.id || this.capture) break;
        await journal.cut(id, open.part, open.partStart, open.length, true, {});
        tail.parts.push(open.part);
      }
    }
    if (id !== this.id) return null;
    for (const part of tail.parts) this.pending.add(part);
    this.learnNext(tail.next.part, tail.next.start);
    return tail;
  }

  /**
   * Tells the hub of parts whose kept sound could not be opened on this device (a lost key):
   * `lostOnDevice` per run of parts, through the speaker session. The report stays in the
   * journal until the hub took it.
   */
  async reportLost() {
    const journal = this.env.journal;
    if (!journal?.lostReports || this.sessionRole !== "speaker" || this.env.reportLost === false || this.id === null) return;
    this.lostSending ??= new Set();
    const id = this.id;
    for (const report of await journal.lostReports(id)) {
      if (this.lostSending.has(report.key) || id !== this.id) continue;
      this.lostSending.add(report.key);
      const command = { kind: "lostOnDevice", part: report.part, last: report.last, why: report.why, bytes: report.bytes };
      this.enqueue((session) =>
        session.send(command).then(
          (answer) => {
            this.lostSending.delete(report.key);
            if (answer?.kind === "taken" || answer?.kind === "alreadyHad") journal.lostSent(id, report.key).catch(() => {});
            return answer;
          },
          (error) => {
            this.lostSending.delete(report.key);
            throw error;
          },
        ),
      );
    }
  }

  // ---- Nadi: the device's stats ------------------------------------------------------------

  /** A speaker session reports its stats every STATS_EVERY_MS (once set up per dictation). */
  watchStats() {
    if (!this.nadi || this.statsTimer !== null || !this.env.every) return;
    this.statsTimer = this.env.every(STATS_EVERY_MS, () => this.sendStats());
  }

  /** After a stop, once every part is finished: stop to drained ends and the last report goes. */
  maybeDrained() {
    if (!this.nadi || this.capture || this.pending.size > 0) return;
    if (this.nadi.drained()) this.sendStats(true).catch(() => {});
  }

  /** Sends one stats report through the speaker session; nothing while it is not the speaker's. */
  async sendStats(final = false) {
    if (!this.nadi || this.ended || this.sessionRole !== "speaker" || !this.session) return;
    const kept = this.env.journal?.kept ? (await this.env.journal.kept()).find((k) => k.dictationId === this.id) : null;
    const command = this.nadi.report({ keptParts: kept?.parts ?? this.pending.size, keptBytes: kept?.bytes ?? 0, quota: this.env.quota?.state, final });
    this.enqueue((session) => session.send(command));
  }

  // ---- the room on the device ------------------------------------------------------------

  /** True for a dictation nothing was recorded into yet (here, or at the hub as far as it said). */
  isNewRecording() {
    return !this.spokeOnce && this.nextPart === 0 && this.nextStart === 0 && this.pending.size === 0;
  }

  /** The hard cap is reached: the capture stops at its exact sample, its last part kept. */
  async quotaPause() {
    if (!this.capture || this.quotaFull || this.ended) return;
    this.quotaFull = true;
    await this.stopCapture("quotaFull");
    this.paused = { part: this.nextPart, offset: 0 };
    this.enqueue((s) => s.send({ kind: "pause" }));
    this.changed();
  }

  /** Room is free again: the speaking tab is asked to start its microphone again. */
  quotaResume() {
    if (!this.quotaFull) return;
    this.quotaFull = false;
    if (this.speakerTab !== null) this.env.post(this.speakerTab, { t: "resumeWanted", dictationId: this.id });
    this.changed();
  }

  /** Connects with this hello as this role. */
  connectAs(opening, role) {
    const { env } = this;
    // Only the newest connection speaks for this dictation: a message from one it replaced (a
    // late event of the dictation before a re-home, say) is ignored, never applied to the new.
    this.linkGen = (this.linkGen ?? 0) + 1;
    const gen = this.linkGen;
    return env.connect({
      url: env.url,
      transport: env.transport,
      // A speaker hands over when another device takes over (a hub of this release).
      hello: { ...opening, role, ...(this.traceparent ? { traceparent: this.traceparent } : {}), ...(role === "speaker" && env.handOver !== false ? { handsOver: true } : {}) },
      token: () => env.token(this.id ?? undefined),
      onMessage: (message) => gen === this.linkGen && this.fromHub(message),
      onState: (state) => gen === this.linkGen && this.linkState(state),
      // While sound waits to go (a capture speaking, parts kept), reconnect attempts stay ≤ 1 s apart.
      urgent: () => this.capture !== null || this.pending.size > 0 || this.held.length > 0,
    });
  }

  linkState(state) {
    if (this.ended) return;
    const was = this.link;
    if (state === "open") this.link = "open";
    else if (state === "reconnecting") this.link = "offline";
    else if (state === "connecting" && was !== "offline") this.link = "connecting";
    if (was === "offline" && this.link === "open" && this.sessionRole === "speaker") {
      this.env.stats.reconnects += 1;
      this.reconnectedAt = this.env.now();
      this.nadi?.backOnline();
      let replayed = 0;
      this.resync(async () => {
        replayed = (await this.replayAll()) ?? 0;
      })
        .then(() => this.nadi && this.enqueue((s) => s.sync().then(() => this.nadi.resumed(replayed))))
        .catch(() => {});
    }
    this.changed();
  }

  fromHub(message) {
    for (const tabId of this.tabs.keys()) this.env.post(tabId, { t: "message", dictationId: this.id, message });
    switch (message.kind) {
      case "welcome":
        // Sankshep parts go only while the current session's welcome says the hub takes them.
        this.sankshepHub = message.sankshep === true;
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
      case "handingOver":
        handOver(this).catch(() => {});
        break;
      case "speakers":
        this.keepSpeakers(message.speakers);
        break;
    }
  }

  /** Keeps a part's speakers in place of what it had; the lowest part goes when full. */
  keepSpeakers(speakers) {
    if (!speakers || !Number.isSafeInteger(speakers.part)) return;
    this.speakers.delete(speakers.part);
    this.speakers.set(speakers.part, speakers);
    while (this.speakers.size > SPEAKERS_KEPT) this.speakers.delete(Math.min(...this.speakers.keys()));
  }

  /** The last speakers of each part, by part, for a tab that attaches. */
  keptSpeakers() {
    return [...this.speakers.values()].sort((a, b) => a.part - b.part);
  }

  fromEvent(event) {
    const done = finishedParts(event);
    if (done.length > 0) {
      for (const part of done) this.pending.delete(part);
      this.keptChanged();
      this.env.journal?.finished(this.id, done).catch(() => {});
      const ends = { phrase: event.phrase, notHeard: event.notHeard }[event.kind];
      const last = Math.max(...done);
      this.learnNext(last + 1, ends ? ends.start + ends.length : this.nextStart);
      this.maybeDrained();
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
      // A handover under way ends with what the hub holds for this browser sent later.
      if (this.handingOver) {
        this.cutShort = true;
        return;
      }
      // Another device took the speaker: this browser's capture stops; what it kept that the hub
      // holds for it goes, then it joins as an editor.
      if (this.speakerTab !== null) this.tabs.get(this.speakerTab).replaced = true;
      this.stopCapture("replaced").catch(() => {});
      this.watchForSpeakerGone();
      comeBack(this).catch(() => {});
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
  rehome() {
    return this.resync(() => this.rehomeNow());
  }

  async rehomeNow() {
    this.rehoming = true;
    const oldId = this.id;
    const newId = await this.env.gone(oldId);
    if (typeof newId !== "string" || newId === "") {
      this.rehoming = false;
      this.end("gone", "no dictation in its place");
      return;
    }
    // Nothing queued for the old dictation goes to the new one: it is numbered for the old.
    this.outbox.length = 0;
    const previous = this.session;
    const journal = this.env.journal;
    await journal?.flushAll(oldId);
    // The sound not in the journal yet (the open part, held sound) moves by the same shift.
    const floor = this.rehomeFloor();
    const moved = journal ? await journal.rehome(oldId, newId, floor) : { partShift: floor.part, startShift: floor.start };
    this.shifts.push(moved);
    this.generation += 1;
    this.env.stats.rehomes = (this.env.stats.rehomes ?? 0) + 1;
    this.nextPart = Math.max(0, this.nextPart - moved.partShift);
    this.nextStart = Math.max(0, this.nextStart - moved.startShift);
    if (this.capture) {
      this.capture.part = Math.max(0, this.capture.part - moved.partShift);
      this.capture.cutter.partStart = Math.max(0, this.capture.cutter.partStart - moved.startShift);
      // The look-back queue and the open part's start are on the same clock: they move too.
      this.capture.partStart = Math.max(0, this.capture.partStart - moved.startShift);
      this.capture.queue = this.capture.queue.map((item) => ({ ...item, start: Math.max(0, item.start - moved.startShift) }));
    }
    this.pending = new Set([...this.pending].map((part) => part - moved.partShift).filter((part) => part >= 0));
    this.id = newId;
    this.env.renamed?.(oldId, newId, this);
    this.session = null;
    previous?.close().catch(() => {});
    this.rehoming = false;
    await this.ensureSession({ kind: "attach", dictationId: newId, role: this.wantedRole(), receivedSeq: 0 });
    await this.replayAll();
    this.changed();
  }

  /**
   * The first part and sample of the sound a re-home moves that is not in the journal: the open
   * part (and its look-back queue), or the next part, and the sound held during the resync.
   */
  rehomeFloor() {
    const parts = [];
    const starts = [];
    if (this.capture) {
      parts.push(this.capture.part);
      starts.push(this.capture.partStart, ...this.capture.queue.map((item) => item.start));
    } else {
      parts.push(this.nextPart);
      starts.push(this.nextStart);
    }
    for (const item of this.held) {
      const { part, partStart } = this.renumbered(item);
      parts.push(part);
      starts.push(partStart);
    }
    return { part: Math.min(...parts), start: Math.min(...starts) };
  }

  end(reason, detail) {
    if (this.ended) return;
    this.ended = { reason, detail };
    if (this.statsTimer !== null) this.env.cancelEvery?.(this.statsTimer);
    this.statsTimer = null;
    this.link = "ended";
    this.stopCapture("ended").catch(() => {});
    // Only an explicit revoke deletes the device's kept sound.
    if (reason === "revoked") this.env.journal?.purge(this.id, reason).catch(() => {});
    this.session?.close().catch(() => {});
    this.changed();
  }

  // ---- sending -------------------------------------------------------------------------

  /**
   * Queues a send to the hub; at most SENDS_OUT_MAX out at once, in order. A send belongs to the
   * dictation it was queued for: after a re-home it is never sent to the new one.
   */
  enqueue(send) {
    this.outbox.push({ id: this.id, send });
    this.pump();
  }

  pump() {
    while (this.out < SENDS_OUT_MAX && this.outbox.length > 0 && this.session && this.link === "open") {
      const { id, send } = this.outbox.shift();
      if (id !== this.id) continue;
      this.out += 1;
      send(this.session)
        .then((answer) => this.answered(answer, id))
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

  answered(answer, id = this.id) {
    if (answer) this.env.stats.lastAckAtMs = this.env.now();
    // An answer of the dictation before a re-home: its part numbers are not this one's.
    if (id !== this.id) return;
    // A refusal is `{ kind: "refused", why: { kind: "gap", expected } }`: the hub misses sound
    // before this frame, so it is sent again from the journal.
    const why = answer?.kind === "refused" ? answer.why : null;
    if (why?.kind === "gap" && Number.isSafeInteger(why.expected) && Number.isSafeInteger(answer.part)) {
      this.resync(() => this.replay(answer.part, why.expected)).catch(() => {});
    }
  }

  /**
   * Runs `work` (a replay, a re-home) with live sound held back, then releases what was held in
   * order: nothing live overtakes the sound being sent again, and nothing is sent under a
   * dictation or part number that no longer holds.
   */
  async resync(work) {
    // A resync may start inside another (a re-home asked for during a replay): live sound stays
    // held until the last of them is done, so none is sent under a number that no longer holds.
    this.resyncs += 1;
    this.resyncing = true;
    try {
      await work();
    } finally {
      this.resyncs -= 1;
      if (this.resyncs === 0) {
        this.resyncing = false;
        const held = this.held;
        this.held = [];
        for (const item of held) {
          const { part, partStart } = this.renumbered(item);
          if (item.kind === "sound") this.sound(part, partStart, item.offset, item.pcm);
          else if (item.kind === "discard") this.discard(part, partStart, item.length, item.why, item.segment).catch(() => {});
          else this.cut(part, partStart, item.length, item.voiced, item.mark).catch(() => {});
        }
      }
    }
  }

  /** A held item's part and start, after the re-homes since it was held. */
  renumbered(item) {
    let { part, partStart } = item;
    for (const shift of this.shifts.slice(item.generation)) {
      part = Math.max(0, part - shift.partShift);
      partStart = Math.max(0, partStart - shift.startShift);
    }
    return { part, partStart };
  }

  sound(part, partStart, offset, pcm) {
    if (this.resyncing) {
      this.held.push({ kind: "sound", part, partStart, offset, pcm, generation: this.generation });
      return Promise.resolve();
    }
    this.env.stats.partsSentSamples = (this.env.stats.partsSentSamples ?? 0) + pcm.length;
    const kept = this.env.journal?.sound(this.id, part, partStart, offset, pcm);
    this.enqueue((session) => session.sound({ part, partStart, offset, pcm }).then((a) => ({ ...a, part })));
    return kept;
  }

  /** A part is complete; `mark`: what is said about it (`label`, `saidAtMs`), when known. */
  async cut(part, partStart, length, voiced, mark = {}) {
    if (this.resyncing) {
      this.held.push({ kind: "cut", part, partStart, length, voiced, mark, generation: this.generation });
      return;
    }
    this.pending.add(part);
    (this.partLengths ??= new Map()).set(part, length);
    this.keptChanged();
    const kept = this.env.journal?.cut(this.id, part, partStart, length, voiced, mark);
    this.env.stats.partsSent += 1;
    this.sendCut(part, partStart, length, voiced, mark, kept);
    await kept;
  }

  /**
   * Sends a cut, live or again from the journal. A part without a voice may end quietly, with no
   * event: once the hub took its cut, the device lets its sound go, under the dictation and part
   * it was sent for (never the numbers of a later re-home).
   */
  sendCut(part, partStart, length, voiced, mark, kept = Promise.resolve()) {
    const id = this.id;
    this.enqueue((session) =>
      session.send(cutCommand(part, partStart, length, voiced, mark, this.env.segmentMarks !== false)).then((answer) => {
        const took = answer?.kind === "taken" || answer?.kind === "alreadyHad";
        if (voiced === false && took) {
          if (id === this.id && this.pending.delete(part)) this.keptChanged();
          Promise.resolve(kept).then(() => this.env.journal?.finished(id, [part])).catch(() => {});
        }
        return answer;
      }),
    );
  }

  /**
   * A part dropped on the device: `why` "short" (a tail too short to hold words) or "silent"
   * (judged silent under voicedRule "share"). The journal keeps the word "discard" with the
   * part's range and why (not its sound) until the hub says the part is discarded, so a discard
   * lost with the link is sent again, the same, and the hub never waits on that part. `segment`:
   * the part is the first of a capture segment, and why the one before ended (see marks.js).
   */
  async discard(part, partStart, length, why, segment = null) {
    if (this.resyncing) {
      this.held.push({ kind: "discard", part, partStart, length, why, segment, generation: this.generation });
      return;
    }
    this.nadi?.discard(why, length);
    const kept = this.env.journal?.discard?.(this.id, part, partStart, length, why, segment);
    this.sendDiscard(part, partStart, length, why, segment);
    await kept;
  }

  /** Sends a discard, live or again from the journal. */
  sendDiscard(part, partStart, length, why, segment) {
    // A hub before 1.1.0-rc.8 knows only the part (option `discardRanges: false`): nothing else is said.
    if (this.env.discardRanges === false) {
      this.enqueue((s) => s.send({ kind: "discard", part }));
      return;
    }
    const field = this.env.segmentMarks !== false ? segmentField(segment) : null;
    this.enqueue((s) => s.send(discardCommand(part, partStart, length, why, field)));
  }

  /** Sends again what the journal keeps from this part and offset on. */
  async replay(part, offset) {
    const journal = this.env.journal;
    if (!journal) return;
    const id = this.id;
    await journal.flushAll?.(id);
    // Rows of parts the hub already finished go now; only the others are sent again.
    await journal.heal?.(id);
    if (id !== this.id) return;
    const rows = chooseRows(this, await journal.from(id, part, offset));
    if (id !== this.id) return;
    let replayed = 0;
    // Parts found unreadable on the way are told to the hub first.
    await this.reportLost();
    for (const row of rows) {
      if (id !== this.id) return replayed;
      if (row.kind === "sound") replayed += row.pcm.length;
      this.env.stats.partsResent += row.kind === "cut" ? 1 : 0;
      if (row.kind === "cut") this.sendCut(row.part, row.partStart, row.length, row.voiced, row.mark);
      else if (row.kind === "discard") this.sendDiscard(row.part, row.partStart, row.length, row.why, row.segment);
      else if (row.kind === "sankshep") enqueueSankshep(this, row.part, row.partStart, row);
      else this.enqueue((s) => s.sound({ part: row.part, partStart: row.partStart, offset: row.offset, pcm: row.pcm }).then((a) => ({ ...a, part: row.part })));
    }
    return replayed;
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
  async speak(tabId, consume, steal, source = "mic", captureId = null) {
    if (this.ended) throw coded("ended", "the dictation ended");
    if (this.tabs.get(tabId)?.role !== "speaker") throw coded("notSpeaker", "this tab is not the speaker");
    const quota = this.env.quota;
    if (quota) {
      // A new recording needs room under the soft cap; one under way may go on until the hard cap.
      try {
        if (this.isNewRecording()) await quota.mayStart();
        else if (this.quotaFull || !quota.mayWrite()) throw coded("quotaFull", "the device's room for kept sound is full");
      } catch (error) {
        throw Object.assign(coded("quotaFull", error.message), { detail: quota.status() });
      }
    }
    if (this.hubSpeakerElsewhere && !steal) throw coded("speakerElsewhere", "another device or tab speaks into this dictation");
    // A stalled capture is let go before anyone speaks: another tab replaces it, its own tab
    // starts again (its locks are free for the new capture either way).
    if (this.stalled) await this.finishStalled(this.stalled.tabId === tabId ? "restarted" : "replaced");
    if (this.capture && this.capture.tabId !== tabId) {
      if (!steal) throw coded("speakerElsewhere", "another tab speaks");
      this.tabs.get(this.capture.tabId).replaced = true;
      await this.stopCapture("replaced");
    }
    if (this.capture) {
      // The same tab speaks again with a new capture: the old one ends, cut and kept.
      await this.stopCapture("restarted");
    }
    this.micFailed = null;
    this.captureError = null;
    this.nadi?.clicked();
    // The hub refused this browser the speaker (another device has it): "use it here" asks the
    // hub to take it over explicitly; a session that is not the speaker's is raised to it.
    await speakerSession(this, steal);
    // Another tab's worker (no SharedWorker), or another worker after a deploy, may speak here:
    // the speaker is a Web Lock too. If it is taken from us, this capture stops as replaced.
    let releaseSpeaker = () => {};
    if (this.env.speakerLock) {
      try {
        releaseSpeaker = await this.env.speakerLock(this.id, steal, () => this.lostLock());
      } catch {
        throw coded("speakerElsewhere", "another tab speaks into this dictation");
      }
    }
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
    // The capture this one replaced keeps its last rows first; what the journal keeps then goes
    // before this capture's sound, numbered before it (see handover.js).
    const releaseWriter = await takeWriter(this.env, this.id);
    try {
      await catchUp(this);
    } catch {
      // the replay goes again after a reconnect
    }
    if (this.paused) {
      this.enqueue((s) => s.send({ kind: "unpause" }));
      this.paused = null;
    }
    const cutter = new Cutter(this.env.cutting, this.env.detector, 16_000, this.nextStart);
    cutter.onFrame = (voice) => this.level(cutter, voice);
    this.speakerTab = tabId;
    this.speakerGone = null;
    this.tabs.get(tabId).replaced = false;
    const lookBack = Math.floor(((this.env.cutting?.lookBackMs ?? 0) * 16_000) / 1000);
    const capture = {
      tabId, captureId, cutter, part: this.nextPart, release, close: () => {}, lastFrameAt: this.env.now(),
      // Frames flow (the first came, no micLost or stopped audio context since): the live watch
      // judges only a flowing capture; `graceUntil`: none before then (the worker stalled).
      flowing: false, graceUntil: 0,
      live: !this.feeding, label: null, saidAtMs: null, queue: [], partStart: this.nextStart, lookBack, releaseWriter,
      // Ison's marks (1.4 on): samples taken, whether frames carry segments, the break the next
      // part says, the microphone lost since the last frame, processing the browser forced on.
      taken: 0, marked: false, segment: null, micLost: null, forced: new Set(),
      // Sankshep: how to ask Ison's worker to encode a part (over the capture port), and whether it can.
      request: consume.request ?? null, sankshepReady: false, codec: "pcm",
    };
    this.capture = capture;
    this.spokeOnce = true;
    // Ison's port stays open until Ison ends the capture (it drains then), even after this side
    // stopped taking its sound; only then, or after a backstop, is the port closed.
    capture.close = consume((event) => {
      // Ison's encoded parts answer this capture's requests, also once it stopped.
      if (event?.type === "encoded") fromEncoded(capture, event);
      else {
        if (this.stalled === capture) this.fromStalled(capture, event);
        if (this.capture === capture) this.fromCapture(event);
        // Closed on the next turn, after Ison's reader has answered "drained" for this end.
        else if (event.type === "end" || event.type === "error") setTimeout(() => capture.closeNow?.(), 0);
      }
    });
    this.changed();
  }

  fromCapture(event) {
    // Nothing here may throw back into Ison: a throw there ends the capture (SINK_FAILED).
    try {
      this.fromCaptureNow(event);
    } catch (error) {
      this.env.stats.workerErrors = (this.env.stats.workerErrors ?? 0) + 1;
      this.env.onWorkerError?.(error);
    }
  }

  fromCaptureNow(event) {
    if (!this.capture) return;
    const capture = this.capture;
    // The microphone went away (muted, ended, lost) or the audio context stopped: frames may stop
    // until it is back, and the tab is not gone; the next frame says they flow again.
    if (stopsFrames(event)) capture.flowing = false;
    if (event.type === "frame") {
      capture.lastFrameAt = this.env.now();
      capture.flowing = true;
      this.nadi?.frame();
      // Ison 1.4 numbers each frame's segment: its marks may come, and it ends the capture itself.
      if (Number.isSafeInteger(event.segment)) capture.marked = true;
      const pcm = new Int16Array(event.pcm, 0, event.samples).slice();
      capture.taken += pcm.length;
      this.take(pcm);
      if (capture.micLost && this.capture === capture) {
        capture.micLost = null;
        this.changed();
      }
    }
    else if (event.type === "sankshep") fromSankshepMark(this, capture, event);
    else if (isMark(event)) fromMark(this, capture, event);
    else if (event.type === "end") this.stopCapture("stopped").catch(() => {});
    else if (event.type === "error") {
      // Only the microphone's own failures say "microphone blocked"; the others end the capture
      // with their code, and the tab may speak again.
      if (MIC_CODES.has(event.code)) this.micFailed = event.code;
      this.captureError = event.code;
      this.stopCapture("failed").catch(() => {});
    } else if (event.type === "track" && event.state === "ended" && !capture.marked) {
      // Ison 1.3 may leave its capture open: the track's end ends it. A marking Ison has said
      // micLost and ends the capture itself (or waits for switchTrack, when asked to).
      this.stopCapture("stopped").catch(() => {});
    }
  }

  /**
   * Takes captured samples. They wait in a short queue until they are older than the policy's
   * look-back (so a cut moved back to a quiet moment never falls in sound already sent), then go
   * to the part they belong to: kept in the journal and sent.
   */
  take(pcm) {
    const capture = this.capture;
    const cutter = capture.cutter;
    const chunkStart = cutter.partStart + cutter.openLength;
    // `at`: the wall time these samples reached the worker, so a part's spoken time is when its
    // first sample came, not when the look-back let it go.
    capture.queue.push({ start: chunkStart, pcm, at: capture.live ? Date.now() : null });
    for (const cut of cutter.push(pcm)) {
      const boundary = cut.partStart + cut.length;
      this.release(capture, boundary);
      if (this.silentPart(cutter, cut)) {
        // Under voicedRule "share" a part without speech-like sound is dropped here, so no
        // recogniser is asked about silence; its samples count as discarded, not sent.
        this.env.stats.partsSentSamples = Math.max(0, (this.env.stats.partsSentSamples ?? 0) - cut.length);
        this.env.stats.silentSamples = (this.env.stats.silentSamples ?? 0) + cut.length;
        this.discard(capture.part, cut.partStart, cut.length, "silent", capture.segment).catch(() => {});
      } else {
        this.cutOpen(capture, cut).catch(() => {});
      }
      capture.part += 1;
      capture.sent = 0;
      capture.saidAtMs = null;
      capture.segment = null;
      capture.partStart = boundary;
    }
    this.release(capture, chunkStart + pcm.length - capture.lookBack);
    this.nextPart = capture.part;
  }

  /** A part the cutter judged silent under voicedRule "share": it is discarded, never heard. */
  silentPart(cutter, cut) {
    return cutter.policy?.voicedRule === "share" && cut.voiced === false;
  }

  /** Sends the queued samples before global sample `upTo` to the open part. */
  release(capture, upTo) {
    while (capture.queue.length > 0 && capture.queue[0].start < upTo) {
      const head = capture.queue[0];
      const take = Math.min(head.pcm.length, upTo - head.start);
      this.partSound(capture, capture.partStart, head.pcm.subarray(0, take), head.at);
      if (take === head.pcm.length) capture.queue.shift();
      else capture.queue[0] = { start: head.start + take, pcm: head.pcm.subarray(take), at: head.at };
    }
  }

  partSound(capture, partStart, pcm, arrivedAt = null) {
    if (pcm.length === 0) return;
    capture.sent ??= 0;
    // When the part's first sample was said: the wall time its first frame reached the worker
    // (kept with the samples while they waited for the look-back).
    if (capture.sent === 0 && capture.saidAtMs == null && capture.live) capture.saidAtMs = arrivedAt ?? Date.now();
    if (takePartSound(this, capture, pcm)) {
      capture.sent += pcm.length;
      return;
    }
    this.sound(capture.part, partStart, capture.sent, pcm.slice());
    capture.sent += pcm.length;
  }

  /** Cuts the open part: whole as Sankshep when it was chosen at its start, else as PCM. */
  cutOpen(capture, cut) {
    const mark = this.markOf(capture);
    if (capture.codec === CODEC) {
      capture.codec = "pcm";
      return cutSankshep(this, capture, { part: capture.part, partStart: cut.partStart, length: cut.length, voiced: cut.voiced }, mark);
    }
    return this.cut(capture.part, cut.partStart, cut.length, cut.voiced, mark);
  }

  /** What is said about the open part: its label, when it was said, the segment it starts. */
  markOf(capture) {
    const mark = {};
    if (capture.label) mark.label = capture.label;
    if (capture.saidAtMs != null) mark.saidAtMs = capture.saidAtMs;
    if (capture.segment) mark.segment = capture.segment;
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
    this.release(capture, Number.MAX_SAFE_INTEGER);
    if (last) {
      const kept = this.cutOpen(capture, last);
      capture.part += 1;
      capture.sent = 0;
      capture.saidAtMs = null;
      capture.segment = null;
      capture.partStart = last.partStart + last.length;
      this.nextPart = capture.part;
      await kept;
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
    if (!capture) {
      if (this.stalled) await this.finishStalled(why);
      return;
    }
    this.capture = null;
    capture.ending = true;
    this.nadi?.stopped();
    let closed = false;
    capture.closeNow = () => {
      if (closed) return;
      closed = true;
      try {
        capture.close();
      } catch {
        // the port is already closed
      }
    };
    setTimeout(capture.closeNow, CLOSE_BACKSTOP_MS).unref?.();
    this.env.post(capture.tabId, { t: "stopCapture", dictationId: this.id, why, captureId: capture.captureId });
    // A scrap too short to hold words is dropped, except at a pause for room: nothing is dropped then.
    const kept = this.endOpen(capture, why === "quotaFull");
    this.nextStart = capture.cutter.partStart;
    capture.release?.();
    if (why !== "paused") this.speakerTab = why === "replaced" ? null : this.speakerTab;
    this.changed();
    try {
      await kept;
    } finally {
      // Its last rows are kept: the next speaker on this device may read the journal now.
      capture.releaseWriter?.();
    }
    this.maybeDrained();
  }

  /**
   * Ends the open part where the capture stands (a stop, a capture segment's end): what waited
   * for the look-back goes to it, then it is cut, or dropped when it is silent under voicedRule
   * "share" or a scrap too short to hold words (`keepAll`: never dropped). Resolves once kept.
   */
  endOpen(capture, keepAll = false) {
    const last = capture.cutter.end();
    // What waited for the look-back belongs to the last part: it goes now.
    this.release(capture, Number.MAX_SAFE_INTEGER);
    let kept = Promise.resolve();
    if (last && this.silentPart(capture.cutter, last) && !keepAll) {
      this.env.stats.partsSentSamples = Math.max(0, (this.env.stats.partsSentSamples ?? 0) - last.length);
      this.env.stats.silentSamples = (this.env.stats.silentSamples ?? 0) + last.length;
      kept = this.discard(capture.part, last.partStart, last.length, "silent", capture.segment);
    } else if (last && last.length < TAIL_SAMPLES_MIN && !keepAll) {
      // A scrap too short to hold words: dropped, so no recogniser is asked about it.
      this.env.stats.partsSentSamples = Math.max(0, (this.env.stats.partsSentSamples ?? 0) - last.length);
      kept = this.discard(capture.part, last.partStart, last.length, "short", capture.segment);
    } else if (last) {
      kept = this.cutOpen(capture, last);
    }
    if (last) {
      capture.part += 1;
      capture.sent = 0;
      capture.saidAtMs = null;
      capture.segment = null;
      capture.partStart = last.partStart + last.length;
    }
    this.nextPart = capture.part;
    return kept;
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
    const stalled = this.stalled;
    if (stalled && this.env.now() - stalled.lastFrameAt > silentMs) return this.finishStalled("gone");
    const capture = this.capture;
    if (capture && this.env.now() - capture.lastFrameAt > silentMs) return this.tabGone(capture.tabId, true);
    return Promise.resolve();
  }

  /**
   * The live watch (see Coordinator.checkLive): a flowing live capture with no frame for
   * `silentMs` means its tab is gone though it kept its lock (frozen, or crashed through
   * DevTools), or a live tab whose capture worker stalled: it stalls (see stall), so a dead tab
   * shows speakerGone at once and a live one goes on by itself. A capture not flowing (no frame yet, the microphone
   * lost, the audio context stopped), a fed recording, a pause (no capture) or a grace after this
   * worker stalled is never judged here; the heartbeat still is.
   */
  checkLive(now, silentMs) {
    const capture = this.capture;
    if (!capture || !capture.live || !capture.flowing || now < capture.graceUntil) return Promise.resolve();
    if (now - capture.lastFrameAt <= silentMs) return Promise.resolve();
    return this.stall();
  }

  /**
   * The soft gone of the live watch: the open part is cut where the capture stands (nothing
   * dropped), the hub is told to pause, and the other tabs see speakerGone and may take over;
   * the capture's tab is not told to stop and keeps its locks, so its frames may come back.
   */
  async stall() {
    const capture = this.capture;
    if (!capture) return;
    this.capture = null;
    this.stalled = capture;
    for (const tab of this.tabs.values()) tab.replaced = false;
    const kept = this.endOpen(capture, true);
    this.nextStart = capture.cutter.partStart;
    this.speakerGone = { part: this.nextPart, offset: 0 };
    this.speakerTab = null;
    this.enqueue((s) => s.send({ kind: "pause" }));
    this.paused = this.speakerGone;
    this.changed();
    await kept;
  }

  /**
   * An event of the stalled capture: its tab is alive. With nobody else speaking meanwhile (no
   * other tab, worker or device, the dictation not ended) the capture goes on by itself, its next
   * part from the very next sample; else it is ended as replaced.
   */
  fromStalled(capture, event) {
    const tab = this.tabs.get(capture.tabId);
    const free = !this.ended && !this.capture && !this.hubSpeakerElsewhere && !this.quotaFull && tab && !tab.replaced;
    if (!free) {
      const why = this.ended ? "ended" : this.quotaFull ? "quotaFull" : "replaced";
      this.finishStalled(why).catch(() => {});
      return;
    }
    this.stalled = null;
    this.capture = capture;
    capture.lastFrameAt = this.env.now();
    capture.graceUntil = 0;
    if (this.paused) this.enqueue((s) => s.send({ kind: "unpause" }));
    this.paused = null;
    this.speakerGone = null;
    this.speakerTab = capture.tabId;
    this.changed();
  }

  /**
   * The hard end of a stalled capture (the heartbeat, a freed lock, another speaker, a stop): its
   * tab is told to stop, its locks and the journal's writer lock go, the dictation stays paused.
   */
  async finishStalled(why) {
    const capture = this.stalled;
    if (!capture) return;
    this.stalled = null;
    this.nadi?.stopped();
    let closed = false;
    capture.closeNow = () => {
      if (closed) return;
      closed = true;
      try {
        capture.close();
      } catch {
        // the port is already closed
      }
    };
    setTimeout(capture.closeNow, CLOSE_BACKSTOP_MS).unref?.();
    this.env.post(capture.tabId, { t: "stopCapture", dictationId: this.id, why, captureId: capture.captureId });
    capture.release?.();
    capture.releaseWriter?.();
    const tab = this.tabs.get(capture.tabId);
    if (why === "replaced" && tab) tab.replaced = true;
    if (why === "gone" && !this.paused && !this.capture && !this.ended) {
      // Another tab said "go on" while it was stalled: it pauses again, now for good.
      this.speakerGone = { part: this.nextPart, offset: 0 };
      this.enqueue((s) => s.send({ kind: "pause" }));
      this.paused = this.speakerGone;
    }
    if (why === "stopped" && this.speakerGone) this.speakerGone = null;
    this.changed();
    this.maybeDrained();
  }

  /** This worker stalled: the capture is not judged by the live watch until `until`. */
  liveGrace(until) {
    if (this.capture) this.capture.graceUntil = Math.max(this.capture.graceUntil, until);
  }

  /** Another worker took the speaker or the microphone: this capture stops, its tab replaced. */
  lostLock() {
    if (!this.capture && this.stalled) {
      const tab = this.tabs.get(this.stalled.tabId);
      if (tab) tab.replaced = true;
      this.finishStalled("replaced").catch(() => {});
      this.watchForSpeakerGone();
      return;
    }
    if (!this.capture) return;
    const tab = this.tabs.get(this.capture.tabId);
    if (tab) tab.replaced = true;
    this.stopCapture("replaced").catch(() => {});
    this.watchForSpeakerGone();
  }

  /**
   * Another tab's worker holds this dictation's speaker: when its lock comes free (that tab closed
   * or crashed), this tab sees speakerGone and may take over again. Once at a time.
   */
  watchForSpeakerGone() {
    if (!this.env.watchSpeaker || this.watching) return;
    this.watching = true;
    this.lockElsewhere = true;
    this.env.watchSpeaker(this.id).then(() => {
      this.watching = false;
      this.lockElsewhere = false;
      if (this.ended || this.capture) return;
      for (const each of this.tabs.values()) each.replaced = false;
      this.hubSpeakerElsewhere = false;
      this.speakerGone = { part: this.nextPart, offset: 0 };
      this.changed();
      adopt(this).catch(() => {});
    });
  }

  /** The speaking tab closed or crashed: pause at the exact sample; any tab may take over. */
  async tabGone(tabId, keepTab = false) {
    if (this.stalled?.tabId === tabId) await this.finishStalled("gone");
    const wasSpeaker = this.capture?.tabId === tabId;
    if (!keepTab) this.tabs.delete(tabId);
    if (wasSpeaker) {
      // The tabs it replaced may take over again: they see speakerGone, not replaced.
      for (const tab of this.tabs.values()) tab.replaced = false;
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
    if (this.quotaFull && !this.capture) return { kind: "quotaFull", part: this.paused?.part ?? this.nextPart, offset: 0 };
    if (this.capture?.tabId === tabId) {
      if (this.link === "offline") return { kind: "offline", keptParts: this.pending.size };
      const speaking = { kind: "speaking", part: this.capture.part, offset: this.capture.sent ?? 0, heardAtMs: this.heardAtMs };
      // Ison's marks: the microphone lost (until sound comes again), processing forced on.
      if (this.capture.micLost) speaking.micLost = this.capture.micLost;
      if (this.capture.forced?.size > 0) speaking.processingForced = [...this.capture.forced].sort();
      return speaking;
    }
    if (this.link === "offline") return { kind: "offline", keptParts: this.pending.size };
    if (this.speakerGone) return { kind: "speakerGone", ...this.speakerGone };
    if (this.paused) return { kind: "paused", ...this.paused };
    if (tab.role === "speaker") {
      if (this.capture || this.hubSpeakerElsewhere || this.lockElsewhere) return { kind: "speakerElsewhere" };
      const holder = this.env.micHolder?.();
      if (holder && holder !== this) return { kind: "micElsewhere", dictationId: holder.id };
      return { kind: "editing" };
    }
    return { kind: tab.role === "editor" ? "editing" : "viewing" };
  }

  /** The count of kept parts changed: shown while offline, so the tabs hear it then. */
  keptChanged() {
    if (this.link === "offline") this.changed();
  }

  changed() {
    for (const tabId of this.tabs.keys()) this.env.post(tabId, { t: "state", dictationId: this.id, state: this.stateFor(tabId) });
    this.env.onChange?.();
  }
}

/** Whether a capture event says frames may stop for a while with the tab still there. */
function stopsFrames(event) {
  if (event.type === "micLost") return true;
  if (event.type === "context") return event.state !== "running";
  return event.type === "track" && event.state !== "unmuted";
}

export function coded(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

/**
 * A cut command, with its mark's keys only when they are known. `rehomedFrom`: where a part a
 * re-home moved was first cut (the journal keeps it on the part's cut row). `segment` (with
 * `segmentMarks`): the capture segment the part starts, and why the one before ended.
 */
function cutCommand(part, partStart, length, voiced, mark = {}, segmentMarks = true) {
  const command = { kind: "cut", part, partStart, length, voiced };
  if (typeof mark.label === "string") command.label = mark.label;
  if (Number.isSafeInteger(mark.saidAtMs)) command.saidAtMs = mark.saidAtMs;
  const from = mark.rehomedFrom;
  if (typeof from?.dictationId === "string" && Number.isSafeInteger(from.part) && from.part >= 0) command.rehomedFrom = { dictationId: from.dictationId, part: from.part };
  const segment = segmentMarks ? segmentField(mark.segment) : null;
  if (segment) command.segment = segment;
  return command;
}

/**
 * A discard command, with the part's range (`partStart`, `length` samples) and `why` ("silent" or
 * "short") when known: a row an older version kept has none, and is sent bare. `segment`: as a
 * cut's.
 */
function discardCommand(part, partStart, length, why, segment = null) {
  const command = { kind: "discard", part };
  if (Number.isSafeInteger(partStart) && partStart >= 0 && Number.isSafeInteger(length) && length > 0) {
    command.partStart = partStart;
    command.length = length;
  }
  if (why === "silent" || why === "short") command.why = why;
  if (segment) command.segment = segment;
  return command;
}
