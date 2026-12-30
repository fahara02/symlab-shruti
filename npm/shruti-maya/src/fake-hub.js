// The fake hub: a model of shruti-server that speaks its WebSocket protocol (docs/protocol.md) to
// the repository's real client, through a fake WebSocket and a fake network that can be cut,
// stalled, delayed or reset. Modelled on the browser package's realistic test hub
// (npm/shruti-browser/test/rehome.test.js): each part ends exactly once and in part order, a part
// that never came is reported missing after a wait, a dropped link's events wait for its return,
// a dictation gone takes its undelivered events with it. Added here: open and attach with
// speakerPresent and takeOver, expiry after `expiryMs` without a session, a kill and a restart
// that keep the journal (events, cuts, ended parts) and lose the sound, `sendAgainFrom` after the
// restart, phrases carrying `soundSha256`, `saidAtMs`, `label`, `rehomedFrom` and `segment`; a drain before a
// restart (`goAway` to every session, `draining` refusals, hearings under way finished); a
// speaker's welcome saying where it goes on (`nextPart`, `nextPartStart`), and a part left
// without its cut (its speaker was replaced) cut at what arrived once a later part came and it
// was quiet; speaker leases, and the hub-led handover of a speaker that says `handsOver`: the old
// speaker is told `handingOver` and the new one welcomed once it left, or after HANDOVER_WAIT_MS,
// when its open part, a few parts after it and the sound it may still have are held for it until
// it comes back with its lease (the held parts it did not send then discarded) or the hold ends
// (what never came is missing). The hold is journalled, as the real hub's: a kill keeps it (not
// the speaker that came back, nor the sound) and a restart holds the same parts again until the
// same moment. With `speakers` on (a hub with `[kantha]`), each phrase is followed by its part's
// `speakers` (fake-speakers.js), kept for sessions that attach.

import { createHash } from "node:crypto";
import { decodeFake } from "./sankshep-codec.js";
import { speakersOf, timesOf } from "./fake-speakers.js";

const HEADER_BYTES = 28;
const MISSING_WAIT_MS = 400;
/** As the real hub: the wait for a speaker that hands over, and what is held when it runs out. */
const HANDOVER_WAIT_MS = 1_500;
const HOLD_MARGIN_MS = 1_000;
const HOLD_SILENCE_MAX_MS = 10_000;
const HOLD_PARTS_AFTER_MAX = 3;
const RATE = 16_000;

function digest(chunks) {
  const hash = createHash("sha256");
  for (const pcm of chunks) hash.update(new Uint8Array(pcm.buffer, pcm.byteOffset, pcm.byteLength));
  return hash.digest("hex");
}

/** The fake network between the client and the fake hub: cut, stall, delay, reset. */
export class FakeNet {
  constructor() {
    this.up = true;
    this.stalled = false;
    this.delayMs = 0;
    this.held = [];
    this.sockets = new Set();
  }
  deliver(work) {
    if (this.stalled) {
      this.held.push(work);
      return;
    }
    setTimeout(work, this.delayMs);
  }
  /** The network is cut: every connection drops, new ones fail until `restore`. */
  cut() {
    this.up = false;
    for (const socket of [...this.sockets]) socket.drop();
  }
  restore() {
    this.up = true;
  }
  /** Bytes stop moving both ways; connections stay open. */
  stall() {
    this.stalled = true;
  }
  unstall() {
    this.stalled = false;
    const held = this.held;
    this.held = [];
    for (const work of held) setTimeout(work, this.delayMs);
  }
  delay(ms) {
    this.delayMs = ms;
  }
  /** Every connection is reset now; new ones are fine. */
  reset() {
    for (const socket of [...this.sockets]) socket.drop();
  }
}

export class FakeHub {
  constructor(rand, hearing, { expiryMs = 120_000, speakerTakeover = true } = {}) {
    this.rand = rand;
    this.hearing = hearing;
    this.expiryMs = expiryMs;
    this.speakerTakeover = speakerTakeover;
    this.net = new FakeNet();
    this.up = true;
    this.dictations = new Map();
    this.nextId = 1;
    this.url = "http://fake-hub.invalid";
    this.token = undefined;
    this.kind = "fake";
    this.log = [];
    const hub = this;
    this.WebSocket = class FakeWebSocket {
      constructor(address, protocols) {
        this.url = address;
        this.protocols = protocols;
        this.readyState = 0;
        this.binaryType = "blob";
        this.session = null;
        setTimeout(() => {
          if (!hub.net.up || !hub.up) {
            this.readyState = 3;
            this.onclose?.({ code: 1006 });
            return;
          }
          this.readyState = 1;
          hub.net.sockets.add(this);
          this.onopen?.({});
        }, hub.net.delayMs);
      }
      send(data) {
        // As a browser's WebSocket: an error while connecting; once closing, the data is dropped.
        if (this.readyState === 0) throw Object.assign(new Error("still connecting"), { name: "InvalidStateError" });
        if (this.readyState !== 1) return;
        const copy = typeof data === "string" ? data : data.slice(0);
        hub.net.deliver(() => {
          if (this.readyState === 1) hub.receive(this, copy);
        });
      }
      close() {
        if (this.readyState >= 2) return;
        this.readyState = 3;
        hub.net.sockets.delete(this);
        hub.disconnected(this);
        setTimeout(() => this.onclose?.({ code: 1000 }), 0);
      }
      /** From the hub to the client. */
      push(value) {
        const text = JSON.stringify(value);
        hub.net.deliver(() => {
          if (this.readyState === 1) this.onmessage?.({ data: text });
        });
      }
      /** The connection is gone (the network, the hub): both sides see it. */
      drop(code = 1006) {
        if (this.readyState >= 2) return;
        this.readyState = 3;
        hub.net.sockets.delete(this);
        hub.disconnected(this);
        setTimeout(() => this.onclose?.({ code }), 0);
      }
      /** The hub drains: `goAway` last, then the socket closes as a restart (1012) a moment later. */
      goAway(retryAfterMs) {
        this.push({ kind: "goAway", retryAfterMs });
        setTimeout(() => hub.net.deliver(() => this.drop(1012)), 100);
      }
      /** The hub ends the session after a last message. */
      end(value) {
        if (value) this.push(value);
        hub.net.deliver(() => this.drop());
      }
    };
  }

  // ---- dictations ---------------------------------------------------------------------

  make(profile) {
    const id = `fd${String(this.nextId++).padStart(4, "0")}`;
    const r = { id, profile, events: [], sound: new Map(), cuts: new Map(), ended: new Map(), next: 0, waitSince: null, gone: false, sessions: new Set(), speaker: null, expiry: null, rebuilt: false, waitTimer: null, highest: -1, end: 0, soundAt: new Map(), leases: 0, lease: null, pending: null, held: null, open: null, openAt: 0 };
    this.dictations.set(id, r);
    this.expireLater(r);
    return r;
  }

  /** The host makes a dictation in place of one that ended (`onGone`). */
  async replacement(_oldId, profile) {
    return this.make(profile).id;
  }

  expireLater(r) {
    clearTimeout(r.expiry);
    r.expiry = null;
    if (r.sessions.size > 0 || r.gone) return;
    r.expiry = setTimeout(() => {
      if (r.sessions.size === 0) {
        r.gone = true;
        this.log.push({ at: Date.now(), kind: "expired", dictationId: r.id });
      }
    }, this.expiryMs);
  }

  emit(r, event) {
    const e = { ...event, seq: r.events.length + 1, at: Date.now() };
    r.events.push(e);
    for (const s of r.sessions) this.deliver(s);
  }

  deliver(s) {
    const r = this.dictations.get(s.dictationId);
    while (s.delivered < r.events.length) {
      const event = r.events[s.delivered];
      s.delivered += 1;
      s.socket.push({ kind: "event", event });
    }
  }

  /** A part's speakers, a moment after its phrase, to every session; kept for those to come. */
  speakersLater(r, part, label, words) {
    const generation = this.generation ?? 0;
    setTimeout(() => {
      if ((this.generation ?? 0) !== generation || r.gone) return;
      const message = speakersOf(r, part, label, words);
      if (!message) return;
      r.speakersKept ??= new Map();
      r.speakersKept.set(part, message);
      for (const s of r.sessions) s.socket.push(message);
    }, 5);
  }

  covered(r, part) {
    let end = 0;
    const got = (r.sound.get(part) ?? []).slice().sort((a, b) => a.offset - b.offset);
    for (const { offset, pcm } of got) if (offset <= end) end = Math.max(end, offset + pcm.length);
    return end;
  }

  samplesOf(r, part, length) {
    const out = new Int16Array(length);
    for (const { offset, pcm } of r.sound.get(part) ?? []) if (offset < length) out.set(pcm.subarray(0, Math.min(pcm.length, length - offset)), offset);
    return out;
  }

  /** Commits ready parts in order; a part that never came is reported missing after a wait. */
  commit(r) {
    if (r.gone || !this.up) return;
    for (;;) {
      if (r.ended.has(r.next)) {
        r.next += 1;
        continue;
      }
      const cut = r.cuts.get(r.next);
      if (cut?.result) {
        const part = r.next;
        const { result } = cut;
        // As the hub's core: an empty answer is notHeard, "emptyAnswer" for a part with a voice
        // and "unvoiced" (silence, no phrase) for a part without one; words written for a part
        // without a voice are a phrase marked fromUnvoiced.
        const unvoiced = cut.voiced === false;
        if (result.text === null || result.text === "") {
          r.ended.set(part, "notHeard");
          const reason = result.text === null ? "allFailed" : unvoiced ? "unvoiced" : "emptyAnswer";
          const notHeard = { part, start: cut.partStart, length: cut.length, reason, gaps: [] };
          if (cut.segment) notHeard.segment = cut.segment;
          this.emit(r, { kind: "notHeard", notHeard });
        } else {
          r.ended.set(part, "phrase");
          const phrase = { part, start: cut.partStart, length: cut.length, text: result.text, language: "en", recogniser: "maya", confidence: 900, gaps: [], times: [] };
          if (result.soundSha256) phrase.soundSha256 = result.soundSha256;
          if (cut.label) phrase.label = cut.label;
          if (cut.saidAtMs !== undefined) phrase.saidAtMs = cut.saidAtMs;
          if (cut.rehomedFrom) phrase.rehomedFrom = cut.rehomedFrom;
          if (cut.segment) phrase.segment = cut.segment;
          if (unvoiced) phrase.fromUnvoiced = true;
          if (this.speakers && result.words) phrase.times = timesOf(cut.partStart, result.words);
          this.emit(r, { kind: "phrase", phrase });
          if (this.speakers) this.speakersLater(r, part, cut.label, result.words);
        }
        r.sound.delete(part);
        r.lastEnd = cut.partStart + cut.length;
        r.next += 1;
        r.waitSince = null;
        continue;
      }
      if (!cut && r.sound.has(r.next)) this.cutByEngine(r, r.next);
      if (cut || r.sound.has(r.next) || this.isHeld(r, r.next)) break;
      const later = [...r.cuts.keys(), ...r.sound.keys()].filter((p) => p > r.next);
      if (later.length === 0) break;
      if (r.waitSince === null) {
        r.waitSince = Date.now();
        clearTimeout(r.waitTimer);
        r.waitTimer = setTimeout(() => this.commit(r), MISSING_WAIT_MS + 5);
        break;
      }
      if (Date.now() - r.waitSince < MISSING_WAIT_MS) break;
      const last = Math.min(...later) - 1;
      for (let p = r.next; p <= last; p++) r.ended.set(p, "missing");
      // As the hub's core: from where the last phrase or notHeard ended (a discard moves nothing)
      // to where the next known part starts.
      const starts = [...r.cuts].filter(([p]) => p > last).map(([, c]) => c.partStart);
      for (const [p, frames] of r.sound) if (p > last && frames.length > 0) starts.push(frames[0].partStart);
      const to = starts.length > 0 ? Math.min(...starts) : null;
      this.emit(r, { kind: "missing", missing: { part: r.next, last, from: r.lastEnd ?? 0, to } });
      r.next = last + 1;
      r.waitSince = null;
    }
  }

  /**
   * As the hub's core: a part with sound and no cut, once a later part came and it had no frame
   * for the wait, will not get its cut (its speaker was replaced): it is cut at what arrived.
   */
  cutByEngine(r, part) {
    if (this.isHeld(r, part)) return;
    const later = [...r.cuts.keys(), ...r.sound.keys()].some((p) => p > part);
    if (!later) return;
    const quietFor = Date.now() - (r.soundAt.get(part) ?? 0);
    if (quietFor < MISSING_WAIT_MS) {
      clearTimeout(r.waitTimer);
      r.waitTimer = setTimeout(() => this.commit(r), MISSING_WAIT_MS - quietFor + 5);
      return;
    }
    const length = this.covered(r, part);
    r.cuts.set(part, { partStart: r.sound.get(part)[0].partStart, length, voiced: true });
    for (const s of r.sessions) s.socket.push({ kind: "note", note: { kind: "cutByEngine", part, length } });
    this.hearLater(r, part);
  }

  /** Where a speaker goes on: the part after every part seen, the sample after all sound. */
  nextFree(r) {
    const held = r.held ?? { last: -1, end: 0 };
    return { nextPart: Math.max(r.highest + 1, r.next, held.last + 1), nextPartStart: Math.max(r.end, held.end) };
  }

  /** True while a part is held for a replaced speaker. */
  isHeld(r, part) {
    return r.held !== null && part >= r.held.first && part <= r.held.last;
  }

  /** A part was seen, up to this sample. */
  saw(r, part, end) {
    r.highest = Math.max(r.highest, part);
    r.end = Math.max(r.end, end);
  }

  /** Hears a part once its cut and all its sound are in. */
  hearLater(r, part) {
    const cut = r.cuts.get(part);
    if (!cut || cut.hearing || this.covered(r, part) < cut.length) return;
    cut.hearing = true;
    // As the hub's core: a part without a voice is heard with no word list (hearUnvoiced "ask",
    // the default) or not at all ("skip": answered empty at once), unless no recogniser takes a
    // part that short (not modelled).
    const samples = this.samplesOf(r, part, cut.length);
    const unvoiced = cut.voiced === false;
    const answer = unvoiced && r.hearUnvoiced === "skip" ? { text: "", latencyMs: 0, fail: false } : this.hearing.hear(samples, { wordList: unvoiced ? [] : (r.wordList ?? []) });
    const soundSha256 = digest([samples]);
    const generation = this.generation ?? 0;
    setTimeout(() => {
      if ((this.generation ?? 0) !== generation || r.gone) return;
      cut.result = { text: answer.fail ? null : answer.text, soundSha256, words: answer.words };
      this.commit(r);
    }, answer.latencyMs);
  }

  // ---- the protocol -------------------------------------------------------------------

  receive(socket, data) {
    if (typeof data === "string") {
      let value;
      try {
        value = JSON.parse(data);
      } catch {
        socket.end({ kind: "problem", path: "message", problem: "not JSON" });
        return;
      }
      if (!socket.session) return this.hello(socket, value);
      if (value.kind === "command") return this.command(socket, value.ask, value.command);
      if (value.kind === "sync") return socket.push({ kind: "synced", ask: value.ask });
      return;
    }
    const view = new DataView(data);
    const ask = Number(view.getBigUint64(0, true));
    const part = view.getUint32(8, true);
    const partStart = Number(view.getBigUint64(12, true));
    const offset = Number(view.getBigUint64(20, true));
    const pcm = new Int16Array(data.slice(HEADER_BYTES));
    this.command(socket, ask, { kind: "sound", part, partStart, offset, pcm });
  }

  hello(socket, hello) {
    if (this.draining !== undefined && this.draining !== null) return socket.end({ kind: "refusal", refusal: { kind: "draining", retryAfterMs: this.draining } });
    let r;
    if (hello.kind === "open") r = this.make(hello.profile);
    else r = this.dictations.get(hello.dictationId);
    if (!r || r.gone) return socket.end({ kind: "refusal", refusal: { kind: "gone" } });
    const s = { socket, dictationId: r.id, role: hello.role, delivered: hello.kind === "attach" ? Math.min(hello.receivedSeq ?? 0, r.events.length) : 0, soundSince: false, handsOver: hello.handsOver === true };
    // The replaced speaker back with its lease while parts are held for it: it sends them.
    if (hello.role === "speaker" && r.held && !r.held.member && typeof hello.lease === "string" && hello.lease === r.held.lease) {
      s.late = true;
      r.held.member = s;
      this.join(r, s, hello.lease);
      socket.push({ kind: "handingOver", waitMs: Math.max(0, r.held.until - Date.now()) });
      return;
    }
    if (hello.role === "speaker" && r.pending) return socket.end({ kind: "refusal", refusal: { kind: "speakerPresent" } });
    if (hello.role === "speaker" && r.speaker && r.speaker.socket.readyState === 1) {
      const leased = typeof hello.lease === "string" && hello.lease === r.lease;
      if (!leased && !(hello.takeOver && this.speakerTakeover)) return socket.end({ kind: "refusal", refusal: { kind: "speakerPresent" } });
      const old = r.speaker;
      if (!leased && old.handsOver) {
        // The old speaker hands over: it is told so, and this one waits for its welcome.
        socket.session = s;
        r.pending = { s, old, timer: setTimeout(() => this.handedOver(r), HANDOVER_WAIT_MS) };
        old.socket.push({ kind: "handingOver", waitMs: HANDOVER_WAIT_MS });
        return;
      }
      old.socket.end({ kind: "closed", reason: "replaced" });
      r.sessions.delete(old);
      r.speaker = null;
    }
    const resumed = hello.role === "speaker" && typeof hello.lease === "string" && hello.lease === r.lease;
    this.join(r, s, hello.role === "speaker" ? (resumed ? r.lease : this.newLease(r)) : null);
  }

  /** A session joins: its welcome (with its lease, for a speaker), the events it lacks, a note. */
  join(r, s, lease) {
    const { socket } = s;
    socket.session = s;
    r.sessions.add(s);
    clearTimeout(r.expiry);
    r.expiry = null;
    if (s.role === "speaker" && !s.late) r.speaker = s;
    const flag = this.sankshep ? { sankshep: true } : {};
    socket.push({ kind: "welcome", dictationId: r.id, role: s.role, latestSeq: r.events.length, ...flag, ...(s.role === "speaker" ? { lease, ...this.nextFree(r) } : {}) });
    this.deliver(s);
    for (const message of r.speakersKept?.values() ?? []) socket.push(message);
    if (r.rebuilt && s.role === "speaker") {
      let part = r.next;
      while (r.ended.has(part)) part += 1;
      socket.push({ kind: "note", note: { kind: "sendAgainFrom", part, offset: 0 } });
    }
  }

  newLease(r) {
    r.leases += 1;
    r.lease = `${r.id}.${r.leases}`;
    return r.lease;
  }

  /**
   * The handover ends: the old speaker left, or the wait ran out. Then its open part, a few parts
   * after it and the sound it may still have are held for it, and its session ends as replaced.
   */
  handedOver(r) {
    const pending = r.pending;
    if (!pending) return;
    r.pending = null;
    clearTimeout(pending.timer);
    const { old, s } = pending;
    if (r.sessions.has(old)) {
      this.hold(r);
      r.sessions.delete(old);
      if (r.speaker === old) r.speaker = null;
      old.socket.end({ kind: "closed", reason: "replaced" });
    }
    if (s.socket.readyState !== 1) return;
    this.join(r, s, this.newLease(r));
  }

  hold(r) {
    if (r.open === null) return;
    const first = r.open;
    const { nextPart, nextPartStart } = this.nextFree(r);
    const heldMs = Math.min(Date.now() - r.openAt, HOLD_SILENCE_MAX_MS) + HOLD_MARGIN_MS;
    const last = Math.max(first + Math.min(Math.floor(heldMs / 1_000), HOLD_PARTS_AFTER_MAX), nextPart - 1);
    const end = nextPartStart + Math.floor((heldMs * RATE) / 1_000);
    r.held = { lease: r.lease, first, last, end, open: first, until: Date.now() + this.expiryMs, used: new Set(), member: null };
    this.armHold(r);
    r.highest = Math.max(r.highest, last);
    r.open = null;
  }

  /** The hold ends at its moment: what has not come is missing; an open part is cut at what arrived. */
  armHold(r) {
    const held = r.held;
    held.timer = setTimeout(() => {
      if (r.held !== held) return;
      r.held = null;
      this.commit(r);
    }, Math.max(0, held.until - Date.now()));
  }

  /** The replaced speaker came back and left: the held parts it did not send are discarded. */
  release(r) {
    const held = r.held;
    if (!held) return;
    r.held = null;
    clearTimeout(held.timer);
    for (let part = held.first; part <= held.last; part += 1) {
      if (held.used.has(part) || part === held.open || r.ended.has(part) || r.cuts.has(part) || r.sound.has(part)) continue;
      r.ended.set(part, "discarded");
      this.emit(r, { kind: "discarded", part });
    }
    this.commit(r);
  }

  /** What a replaced speaker that came back may send: sound, cuts and discards of held parts within the held sound. */
  heldTakes(r, command) {
    const held = r.held;
    if (!held || !["sound", "cut", "discard"].includes(command.kind)) return false;
    if (command.part < held.first || command.part > held.last) return false;
    const end = command.kind === "sound" ? command.partStart + command.offset + command.pcm.length : command.kind === "cut" ? command.partStart + command.length : 0;
    if (end > held.end) return false;
    held.used.add(command.part);
    return true;
  }

  disconnected(socket) {
    const s = socket.session;
    if (!s) return;
    const r = this.dictations.get(s.dictationId);
    if (!r) return;
    if (r.pending?.s === s) {
      clearTimeout(r.pending.timer);
      r.pending = null;
    }
    r.sessions.delete(s);
    if (r.speaker === s) r.speaker = null;
    if (r.pending?.old === s) this.handedOver(r);
    if (r.held?.member === s) this.release(r);
    this.expireLater(r);
  }

  command(socket, ask, command) {
    const s = socket.session;
    const r = this.dictations.get(s.dictationId);
    const answer = (value) => socket.push({ kind: "answer", ask, answer: value });
    if (r.gone) return socket.end({ kind: "closed", reason: "expired" });
    // Sankshep: a whole part as packets (the fake codec), taken only when the hub says it in its
    // welcome; decoded, it goes on as the part's PCM, as the real hub's sidecar does.
    if (command.kind === "sound" && command.codec !== undefined) {
      if (!this.sankshep) return socket.end({ kind: "problem", path: "message.command.codec", problem: "Sankshep is not enabled on this hub" });
      const pcm = decodeFake(command);
      if (!pcm) return answer({ kind: "refused", why: { kind: "conflict", rule: "sankshep not decoded" } });
      this.sankshepParts = (this.sankshepParts ?? 0) + 1;
      command = { kind: "sound", part: command.part, partStart: command.partStart, offset: command.offset, pcm };
    }
    // A replaced speaker back to send what is held for it sends only that.
    if (s.late && !this.heldTakes(r, command)) return socket.push({ kind: "notAllowed", ask });
    // Only the speaker's session may send sound and cut, discard or pause (as the hub's roles).
    if (!s.late && ["sound", "cut", "discard", "pause", "unpause"].includes(command.kind) && r.speaker !== s) return socket.push({ kind: "notAllowed", ask });
    if (r.speaker === s && command.kind === "sound") {
      r.open = command.part;
      r.openAt = Date.now();
    } else if (r.speaker === s && (command.kind === "cut" || command.kind === "discard") && r.open === command.part) r.open = null;
    switch (command.kind) {
      case "sound": {
        r.rebuilt = false;
        if (r.ended.has(command.part)) return answer({ kind: "alreadyHad" });
        const expected = this.covered(r, command.part);
        if (command.offset > expected) return answer({ kind: "refused", why: { kind: "gap", expected } });
        const list = r.sound.get(command.part) ?? [];
        list.push({ offset: command.offset, pcm: command.pcm, partStart: command.partStart });
        r.sound.set(command.part, list);
        r.soundAt.set(command.part, Date.now());
        this.saw(r, command.part, command.partStart + command.offset + command.pcm.length);
        answer({ kind: "taken" });
        this.hearLater(r, command.part);
        return;
      }
      case "cut": {
        if (r.cuts.has(command.part) || r.ended.has(command.part)) return answer({ kind: "alreadyHad" });
        r.cuts.set(command.part, { partStart: command.partStart, length: command.length, voiced: command.voiced, label: command.label, saidAtMs: command.saidAtMs, rehomedFrom: command.rehomedFrom, segment: command.segment });
        this.saw(r, command.part, command.partStart + command.length);
        answer({ kind: "taken" });
        this.hearLater(r, command.part);
        return;
      }
      case "discard": {
        if (r.ended.has(command.part)) return answer({ kind: "alreadyHad" });
        r.ended.set(command.part, "discarded");
        this.saw(r, command.part, (command.partStart ?? 0) + (command.length ?? 0));
        r.cuts.delete(command.part);
        r.sound.delete(command.part);
        answer({ kind: "taken" });
        // A discard that says its range (`partStart`, `length`, `why`, `segment`) is told with it.
        const range = {};
        for (const key of ["partStart", "length", "why", "segment"]) if (command[key] !== undefined) range[key] = command[key];
        this.emit(r, { kind: "discarded", part: command.part, ...range });
        this.commit(r);
        return;
      }
      default:
        return answer({ kind: "taken" });
    }
  }

  // ---- faults -------------------------------------------------------------------------

  /** The hub process dies: every connection drops, none is taken; the sound in memory goes. */
  kill() {
    this.up = false;
    this.generation = (this.generation ?? 0) + 1;
    for (const socket of [...this.net.sockets]) socket.drop();
    for (const r of this.dictations.values()) {
      clearTimeout(r.expiry);
      clearTimeout(r.waitTimer);
      r.sound.clear();
      // Speakers live in the hub's memory: a restart forgets them and their numbers.
      r.speakersKept = new Map();
      r.speakerKeys = new Map();
      r.people = new Map();
      for (const [part, cut] of r.cuts) if (!r.ended.has(part)) r.cuts.set(part, { ...cut, hearing: false, result: undefined });
      r.sessions.clear();
      r.speaker = null;
      // A handover under way is work in hand: gone. What is held for a replaced speaker is
      // journalled and stays, but not the speaker that came back nor what it sent.
      clearTimeout(r.pending?.timer);
      clearTimeout(r.held?.timer);
      r.pending = null;
      if (r.held) r.held = { ...r.held, timer: null, used: new Set(), member: null };
      r.open = null;
    }
  }

  /** Hearings under way now: a part cut, its sound in, its answer not yet. */
  hearingsUnderWay() {
    let count = 0;
    for (const r of this.dictations.values()) if (!r.gone) for (const cut of r.cuts.values()) if (cut.hearing && !cut.result) count += 1;
    return count;
  }

  /**
   * Drains as the real hub before a restart: new hellos are refused as `draining`, every session
   * ends with `goAway { retryAfterMs }`, hearings under way get `graceMs` to end (their phrases are
   * kept), then the process stops (the sound in memory goes) with 0. `restart()` brings it back.
   */
  async drain({ retryAfterMs = 1_000, graceMs = 20_000 } = {}) {
    this.draining = retryAfterMs;
    for (const socket of [...this.net.sockets]) if (socket.session) socket.goAway(retryAfterMs);
    const end = Date.now() + graceMs;
    while (this.hearingsUnderWay() > 0 && Date.now() < end) await new Promise((resolve) => setTimeout(resolve, 10));
    // The listeners stay a moment so every goAway is read.
    await new Promise((resolve) => setTimeout(resolve, 250));
    this.kill();
    this.draining = null;
    return { code: 0, signal: null };
  }

  /** The hub starts again from its journal: each dictation rebuilt, its expiry running. */
  restart() {
    this.up = true;
    for (const r of this.dictations.values()) {
      if (r.gone) continue;
      r.rebuilt = true;
      // The journal kept the cuts but not their sound: those parts wait for their sound again.
      // A hold is held again until its moment; one whose moment passed while the hub was down
      // ends now.
      if (r.held && r.held.until > Date.now()) this.armHold(r);
      else if (r.held) {
        r.held = null;
        this.commit(r);
      }
      this.expireLater(r);
    }
  }

  async stop() {
    this.kill();
  }
}
