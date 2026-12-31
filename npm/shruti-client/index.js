// @fhr-den/symlab-shruti-client: a client of a Symlab Shruti server (crates/shruti-serve) for
// browsers and Node 22 or newer. No dependencies. One API over three transports:
//
//   "ws"   WebSocket: JSON text, sound as binary messages.
//   "sse"  server-sent events for the hub's messages, POST for commands.
//   "poll" long polling over plain HTTP, POST for commands.
//
// The client keeps the number of the last event it has. When the connection drops it connects
// again with a growing pause and attaches after that event, so you get every event once, in
// order, without doing anything. A connection counts as up only once the server has answered
// (the stream's first response, or a welcome); the pause grows until a welcome or an answer
// arrives, and is capped (`reconnectPauseMs`). When the
// server no longer knows an HTTP session (404), the client opens a fresh one that attaches after
// the last event it has. A server that drains before a restart says `goAway { retryAfterMs }` as
// the session's last message, and refuses new sessions as `draining` meanwhile: the client comes
// back to the same URL after that pause, planned in the same place as every reconnect, and
// neither counts as a failure. Not certified.

const HEADER_BYTES = 28;
/** The first pause before connecting again; it doubles with each failed attempt, up to a cap. */
const BACKOFF_FIRST_MS = 100;
/** The cap while the application has something waiting to go (`urgent()`, a capture speaking). */
const BACKOFF_URGENT_MAX_MS = 1_000;
/** The cap otherwise. */
const BACKOFF_MAX_MS = 5_000;
/**
 * How long a WebSocket that fired `error` may take to fire `close` before it counts as closed
 * (Node.js 22's fires only `error` when a connection drops during the handshake).
 */
const ERROR_CLOSE_WAIT_MS = 250;
const POLL_WAIT_S = 25;
/** Refusals worth trying again after a pause: the hub may say yes a moment later. */
const PASSING_REFUSALS = new Set(["speakerPresent", "overLimit", "noId", "journalFailed", "draining"]);
/** The pause after `goAway` or a `draining` refusal when the server names none. */
const AWAY_DEFAULT_MS = 1_000;

/** Opens or attaches to a dictation and keeps the session going. */
export async function connect(options) {
  const session = new Session(options);
  await session.start();
  return session;
}

/**
 * The pause before reconnect attempt `attempt` (0 for the first after a drop), in ms:
 * 100 · 2^attempt, capped at 1 s when `urgent` (sound is waiting) and at 5 s otherwise, then
 * jittered down to between half and all of it, so many clients that lost one hub do not come
 * back in step. Urgent: 50–100, 100–200, 200–400, 400–800, then 500–1000 ms per attempt; else
 * the same up to 400–800, then 800–1600, 1600–3200, then 2500–5000 ms.
 */
export function reconnectPauseMs(attempt, urgent = false, random = Math.random) {
  const cap = urgent ? BACKOFF_URGENT_MAX_MS : BACKOFF_MAX_MS;
  const pause = Math.min(cap, BACKOFF_FIRST_MS * 2 ** Math.min(attempt, 30));
  return Math.round(pause * (0.5 + random() / 2));
}

/** Sound samples as `pcm16le` base64, the form JSON carries. */
export function pcm16le(samples) {
  const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
  let text = "";
  for (let index = 0; index < bytes.length; index += 0x8000) {
    text += String.fromCharCode(...bytes.subarray(index, index + 0x8000));
  }
  return btoa(text);
}

/** A binary sound message: ask, part, partStart, offset, then the samples, little-endian. */
export function soundMessage(ask, { part, partStart, offset, pcm }) {
  const buffer = new ArrayBuffer(HEADER_BYTES + pcm.length * 2);
  const view = new DataView(buffer);
  view.setBigUint64(0, BigInt(ask), true);
  view.setUint32(8, part, true);
  view.setBigUint64(12, BigInt(partStart), true);
  view.setBigUint64(20, BigInt(offset), true);
  pcm.forEach((sample, index) => view.setInt16(HEADER_BYTES + index * 2, sample, true));
  return buffer;
}

/** The most parts whose speakers a session keeps, as the hub does. */
export const SPEAKERS_PARTS_MAX = 4096;

/** Keeps a part's speakers in place of what it had; the lowest part goes when full. */
function keepSpeakers(kept, speakers) {
  if (!speakers || !Number.isSafeInteger(speakers.part)) return;
  kept.delete(speakers.part);
  kept.set(speakers.part, speakers);
  while (kept.size > SPEAKERS_PARTS_MAX) kept.delete(Math.min(...kept.keys()));
}

class Session {
  constructor(options) {
    this.base = options.url.replace(/\/$/, "");
    // A token, or a function that gives one (sync or async), asked again before every connection.
    this.tokenSource = options.token ?? null;
    this.token = typeof this.tokenSource === "function" ? null : this.tokenSource;
    this.transport = options.transport ?? "ws";
    this.hello = options.hello;
    this.onMessage = options.onMessage ?? (() => {});
    this.onState = options.onState ?? (() => {});
    this.reconnect = options.reconnect ?? true;
    this.urgent = typeof options.urgent === "function" ? options.urgent : () => false;
    this.dictationId = null;
    this.role = this.hello.role;
    this.latestSeq = 0;
    this.readiness = null;
    // The last `speakers` of each part (the hub sends them after the part's phrase, unnumbered,
    // and again after a reconnect's catch-up), at most SPEAKERS_PARTS_MAX parts.
    this.speakers = new Map();
    this.lastSeq = this.hello.kind === "attach" ? this.hello.receivedSeq ?? 0 : 0;
    this.ask = 0;
    this.pending = new Map();
    this.closing = false;
    this.attempt = 0;
    this.waiting = false;
    this.link = null;
    this.lease = typeof this.hello.lease === "string" ? this.hello.lease : null;
    // Set by goAway (or a draining refusal): the next reconnect waits this long, and the
    // attempts start again from the first, as the server went away on purpose.
    this.awayMs = null;
  }

  /** The first connection: a refusal rejects. */
  async start() {
    await this.open(this.hello);
  }

  /** Sends a command; resolves with the core's answer (`{ kind: "taken" }` …). */
  async send(command) {
    this.ask += 1;
    const ask = this.ask;
    const message = { kind: "command", ask, command };
    if (this.transport === "ws") return this.viaSocket(ask, JSON.stringify(message));
    return this.post("commands", JSON.stringify(message));
  }

  /** Sends sound: `{ part, partStart, offset, pcm: Int16Array }`. */
  async sound(frame) {
    this.ask += 1;
    const ask = this.ask;
    if (this.transport === "ws") return this.viaSocket(ask, soundMessage(ask, frame));
    return this.post("sound", soundMessage(ask, frame));
  }

  /** Resolves once every message queued before it has arrived. */
  async sync() {
    this.ask += 1;
    const ask = this.ask;
    const arrived = new Promise((resolve, reject) => this.pending.set(`sync-${ask}`, { resolve, reject }));
    const message = JSON.stringify({ kind: "sync", ask });
    if (this.transport === "ws") this.link.socket.send(message);
    else await this.post("commands", message);
    return arrived;
  }

  /** Leaves the dictation and stops reconnecting. */
  async close() {
    this.closing = true;
    if (this.transport === "ws") this.link?.socket.close(1000);
    else if (this.link) {
      this.link.abort.abort();
      await this.request("DELETE", `/v1/sessions/${this.link.session}`).catch(() => {});
    }
    this.fail(new Error("closed"));
  }

  // ---- connecting --------------------------------------------------------------------------

  async open(hello) {
    this.onState("connecting");
    if (typeof this.tokenSource === "function") this.token = (await this.tokenSource()) ?? null;
    if (this.transport === "ws") await this.openSocket(hello);
    else await this.openHttp(hello);
    // The attempts start again from the first pause only when a welcome arrives (`deliver`).
    this.onState("open");
  }

  resumeHello() {
    const hello = { kind: "attach", dictationId: this.dictationId, role: this.role, receivedSeq: this.lastSeq };
    if (this.hello.onBehalfOf !== undefined) hello.onBehalfOf = this.hello.onBehalfOf;
    // The dictation's trace (Nadi) goes with every hello of it, the client's own resumes included.
    if (typeof this.hello.traceparent === "string") hello.traceparent = this.hello.traceparent;
    // A speaker resumes with its lease (a 1.1 hub gives one), so a stale connection of the same
    // person cannot take its place, and it never takes another's.
    if (this.lease) hello.lease = this.lease;
    // A speaker that hands over says so again on every connection.
    if (this.hello.handsOver === true) hello.handsOver = true;
    return hello;
  }

  /**
   * The connection dropped: connect again. The one place a reconnect is planned: after
   * `reconnectPauseMs(attempt, urgent())`, or at once when the browser says it is `online` again
   * (the attempts then start again from the first). After `goAway` or a `draining` refusal the
   * attempts start again from the first and the one pause is the server's `retryAfterMs`: a
   * restart is no failure. A refusal that may pass is tried again the same way; any other ends
   * the session.
   */
  dropped() {
    if (this.waiting) return;
    this.fail(new Error("disconnected; a resend is safe: it counts once"));
    if (this.closing || !this.reconnect || !this.dictationId) {
      this.onState("closed");
      return;
    }
    this.waiting = true;
    this.onState("reconnecting");
    let pause;
    if (this.awayMs !== null) {
      pause = this.awayMs;
      this.awayMs = null;
      this.attempt = 0;
    } else {
      pause = reconnectPauseMs(this.attempt, Boolean(this.urgent()));
      this.attempt += 1;
    }
    const events = typeof globalThis.addEventListener === "function" ? globalThis : null;
    let timer = null;
    const again = () => {
      if (timer === null) return;
      clearTimeout(timer);
      timer = null;
      events?.removeEventListener?.("online", online);
      if (this.closing) {
        this.waiting = false;
        return;
      }
      this.open(this.resumeHello()).then(() => { this.waiting = false; }, (problem) => {
        this.waiting = false;
        const refusal = problem && problem.refusal;
        if (refusal?.kind === "draining") this.away(refusal.retryAfterMs);
        if (refusal && !PASSING_REFUSALS.has(refusal.kind)) {
          this.closing = true;
          this.onState("closed");
          this.onMessage({ kind: "refusal", refusal });
          return;
        }
        this.dropped();
      });
    };
    const online = () => {
      this.attempt = 0;
      again();
    };
    timer = setTimeout(again, pause);
    events?.addEventListener("online", online);
  }

  /** The server drains before a restart: the next reconnect waits `ms`, as no failure. */
  away(ms) {
    this.awayMs = Number.isSafeInteger(ms) && ms >= 0 ? ms : AWAY_DEFAULT_MS;
  }

  /** Failed attempts since the last welcome or answer: the pause before the next grows with it. */
  get failures() {
    return this.attempt;
  }

  /** The server no longer knows this HTTP session: drop it, and the next connection opens a fresh one. */
  sessionGone() {
    this.link?.abort?.abort();
    this.link = null;
    this.dropped();
  }

  fail(problem) {
    for (const waiting of this.pending.values()) waiting.reject(problem);
    this.pending.clear();
  }

  // ---- messages ----------------------------------------------------------------------------

  deliver(value) {
    switch (value.kind) {
      case "welcome":
        this.dictationId = value.dictationId;
        this.latestSeq = value.latestSeq;
        if (typeof value.lease === "string") this.lease = value.lease;
        this.attempt = 0;
        break;
      case "event":
        if (value.event.seq <= this.lastSeq) return;
        this.lastSeq = value.event.seq;
        break;
      case "snapshot":
        this.lastSeq = value.latestSeq;
        break;
      case "readiness":
        this.readiness = value.readiness;
        break;
      case "speakers":
        keepSpeakers(this.speakers, value.speakers);
        break;
      case "answer":
      case "notAllowed": {
        // The server answers: the next drop starts again from the first, short pause.
        this.attempt = 0;
        const waiting = this.pending.get(value.ask);
        if (waiting) { this.pending.delete(value.ask); waiting.resolve(answerOf(value)); }
        break;
      }
      case "synced": {
        const waiting = this.pending.get(`sync-${value.ask}`);
        if (waiting) { this.pending.delete(`sync-${value.ask}`); waiting.resolve(); }
        return;
      }
      case "closed":
        if (value.reason !== "tooSlow") this.closing = true;
        break;
      case "goAway":
        // The session's last message: the connection closes next, and the client comes back.
        this.away(value.retryAfterMs);
        break;
    }
    this.onMessage(value);
  }

  // ---- WebSocket ---------------------------------------------------------------------------

  openSocket(hello) {
    return new Promise((resolve, reject) => {
      const url = this.base.replace(/^http/, "ws") + "/v1/ws";
      const protocols = ["shruti.v1"].concat(this.token ? [`bearer.${this.token}`] : []);
      const socket = new WebSocket(url, protocols);
      socket.binaryType = "arraybuffer";
      let welcomed = false;
      socket.onopen = () => socket.send(JSON.stringify(hello));
      socket.onmessage = ({ data }) => {
        const value = JSON.parse(data);
        if (!welcomed && value.kind === "refusal") { reject(value); return; }
        if (!welcomed && value.kind === "welcome") { welcomed = true; resolve(); }
        this.deliver(value);
      };
      // Closed once, whichever comes: `close`, or an `error` with no `close` after it (Node.js 22
      // fires only `error` when a connection drops during the handshake).
      let closed = false;
      const gone = () => {
        if (closed) return;
        closed = true;
        try {
          if (socket.readyState < 2) socket.close();
        } catch {
          // a socket still connecting may refuse close(): it is let go either way
        }
        if (!welcomed) reject(new Error("the connection closed before a welcome"));
        else if (this.link?.socket === socket) this.dropped();
      };
      socket.onclose = gone;
      socket.onerror = () => {
        if (socket.readyState === 3) gone();
        else setTimeout(gone, ERROR_CLOSE_WAIT_MS);
      };
      this.link = { socket };
    });
  }

  viaSocket(ask, data) {
    const answered = new Promise((resolve, reject) => this.pending.set(ask, { resolve, reject }));
    this.link.socket.send(data);
    return answered;
  }

  // ---- server-sent events and long polling -------------------------------------------------

  async openHttp(hello) {
    if (hello.kind === "attach" && this.transport === "sse" && this.link?.session) {
      // The same HTTP session: the stream resumes with Last-Event-ID and begins with a welcome.
      try {
        await this.stream(this.link.session, true);
        return;
      } catch (problem) {
        // No answer at all: the session may still be there. A refused resume ends the HTTP
        // session on the server; 404: it is gone already. Either way the next one is fresh.
        if (problem.status === undefined) throw problem;
        this.link = null;
        if (problem.status !== 404) throw problem;
      }
    }
    const response = await this.request("POST", "/v1/sessions", JSON.stringify(hello));
    const value = await response.json();
    if (response.status !== 201) throw value;
    this.deliver(value.welcome);
    if (this.transport === "sse") await this.stream(value.session, false);
    else await this.poll(value.session, true);
  }

  /** Opens the session's stream; resolves once the server answered it with 200, then reads on. */
  async stream(session, resume) {
    const abort = new AbortController();
    this.link = { session, abort };
    const headers = { Accept: "text/event-stream", ...this.auth() };
    if (resume && this.lastSeq) headers["Last-Event-ID"] = String(this.lastSeq);
    const response = await fetch(`${this.base}/v1/sessions/${session}/events`, { headers, signal: abort.signal });
    if (!response.ok) {
      abort.abort();
      throw await refusedResponse("stream", response);
    }
    this.read(response, abort).catch(() => {
      if (!abort.signal.aborted && this.link?.abort === abort) this.dropped();
    });
  }

  /** Reads a stream of server-sent events until it ends. */
  async read(response, abort) {
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    let pending = "";
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      pending += value;
      let end;
      while ((end = pending.indexOf("\n\n")) >= 0) {
        const block = pending.slice(0, end);
        pending = pending.slice(end + 2);
        const data = block.split("\n").filter((line) => line.startsWith("data:"))
          .map((line) => line.slice(5).replace(/^ /, "")).join("\n");
        if (data && !abort.signal.aborted) this.deliver(JSON.parse(data));
      }
    }
    throw new Error("the stream ended");
  }

  async poll(session, first) {
    const abort = new AbortController();
    this.link = { session, abort };
    const once = async (wait) => {
      const path = `/v1/sessions/${session}/events?after=${this.lastSeq}&wait=${wait}`;
      const response = await this.request("GET", path, undefined, abort.signal);
      if (response.status !== 200) throw await refusedResponse("poll", response);
      const { messages } = await response.json();
      for (const message of messages) this.deliver(message);
      if (messages.some((message) => message.kind === "goAway")) throw new Error("the server went away");
      return messages.some((message) => message.kind === "closed");
    };
    if (first) await once(0);
    (async () => {
      for (;;) if (await once(POLL_WAIT_S)) return;
    })().catch((problem) => {
      if (abort.signal.aborted || this.link?.abort !== abort) return;
      // A refused resume ends the HTTP session on the server: the next connection opens a fresh one.
      if (problem.status !== undefined) this.link = null;
      this.dropped();
    });
  }

  /** Posts to the session; a session the server no longer knows (404) is replaced by a fresh one. */
  async post(path, body) {
    const session = this.link?.session;
    if (!session) throw new Error("disconnected; a resend is safe: it counts once");
    const response = await this.request("POST", `/v1/sessions/${session}/${path}`, body);
    if (response.status === 404) {
      if (this.link?.session === session) this.sessionGone();
      throw new Error("the session is gone; a fresh one is on its way, and a resend is safe");
    }
    if (response.status === 202) return undefined;
    return answerOf(await response.json());
  }

  auth() {
    return this.token ? { Authorization: `Bearer ${this.token}` } : {};
  }

  request(method, path, body, signal) {
    const headers = { ...this.auth() };
    if (typeof body === "string") headers["Content-Type"] = "application/json";
    if (body instanceof ArrayBuffer) headers["Content-Type"] = "application/octet-stream";
    return fetch(this.base + path, { method, headers, body, signal });
  }
}

/** An error for a stream or poll the server did not take, with its status and any refusal. */
async function refusedResponse(what, response) {
  const error = new Error(`${what} refused: ${response.status}`);
  error.status = response.status;
  const body = await response.json().catch(() => null);
  if (body && body.kind === "refusal") error.refusal = body.refusal;
  return error;
}

/** The answer in a response: `{ kind: "taken" }`, `{ kind: "notAllowed" }`, `{ kind: "closed", reason }` … */
function answerOf(value) {
  if (value.kind === "answer") return value.answer;
  return value;
}
