// An emulated browser profile in Node.js: tabs, a shared worker (or one dedicated worker per tab
// where there is no SharedWorker), Web Locks, IndexedDB, page hide and show, and Ison-style
// captures. The engine's own code runs unchanged: each tab imports npm/shruti-browser's index.js
// and calls openShrutiBrowser; the worker is npm/shruti-browser's src/worker.js. Each tab and
// worker is a scope of its own (hooks.js), so one can crash (its locks let go, its timers and
// captures stop, its port silent), hang (its timers and captures stop, its locks kept) or be
// hidden in the back/forward cache, as a page is.

import { MessageChannel } from "node:worker_threads";
import { register } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";
import { LockManager } from "./locks.js";
import { FakeIndexedDB } from "./fake-idb.js";
import { FRAME, RATE } from "./sound.js";
import { encodeFake } from "./sankshep-codec.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const npm = path.resolve(here, "../..");
const url = (p) => pathToFileURL(p).href;
export const PATHS = {
  browser: url(path.join(npm, "shruti-browser")) + "/",
  client: url(path.join(npm, "shruti-client")) + "/",
  scopeModule: url(path.join(here, "scope.js")),
  isonSink: url(path.join(here, "ison-sink.js")),
  clientTap: url(path.join(here, "client-tap.js")),
};
PATHS.scopedFiles = [PATHS.isonSink, PATHS.clientTap];
const BROWSER_INDEX = PATHS.browser + "index.js";
const WORKER = PATHS.browser + "src/worker.js";

let registered = false;
function hooks() {
  if (registered) return;
  registered = true;
  register(url(path.join(here, "hooks.js")), { data: PATHS });
  globalThis.__mayaScopes ??= new Map();
}

let scopes = 0;

/** The globals of one tab or worker, with timers and sockets it can lose all at once. */
export class Scope {
  constructor(browser, kind, extra = {}) {
    scopes += 1;
    this.id = `${browser.name}-${kind}${scopes}`;
    this.browser = browser;
    this.dead = false;
    this.frozen = false;
    this.timers = new Set();
    this.sockets = new Set();
    this.onKill = [];
    this.locks = browser.locks.client(this.id);
    const scope = this;
    this.navigator = {
      locks: this.locks,
      storage: {
        persist: async () => true,
        estimate: async () => ({ usage: browser.usage() + browser.otherUsage, quota: browser.quotaBytes }),
      },
    };
    this.indexedDB = browser.idb.api();
    this.performance = globalThis.performance;
    this.fetch = (...a) => globalThis.fetch(...a);
    const Base = browser.hub.WebSocket;
    const asBrowser = browser.hub.kind === "real";
    this.WebSocket = class extends Base {
      constructor(address, protocols) {
        // A device offline (`Browser.offline`) reaches nothing: the connection fails.
        const refused = browser.isOffline;
        super(refused && asBrowser ? "ws://127.0.0.1:9/" : address, protocols);
        scope.sockets.add(this);
        this.mayaRefused = refused;
        // While its device is offline a connection that was open passes nothing either way, and
        // neither side hears it close; the device sees the close once it is back online.
        const gate = (name) => {
          let handler = null;
          Object.defineProperty(this, name, {
            get: () => (asBrowser ? handler : (event) => this.mayaPass(name, handler, event)),
            set: (fn) => (handler = fn),
            configurable: true,
          });
          return () => handler;
        };
        if (!asBrowser) {
          gate("onmessage");
          gate("onclose");
          gate("onopen");
          return;
        }
        // As a browser's WebSocket: a failed connection fires `error`, then always `close`.
        // (Node.js 22's WebSocket fires only `error` when the connection drops during the
        // handshake, and stays CONNECTING.) `close` reaches `onclose` once.
        const onclose = gate("onclose");
        const onmessage = gate("onmessage");
        let closed = false;
        const fire = (event) => {
          if (closed) return;
          if (this.mayaOff) {
            this.mayaClosedWhileOff = event;
            return;
          }
          closed = true;
          onclose()?.call(this, event);
        };
        this.mayaFire = fire;
        this.addEventListener("message", (event) => {
          if (!this.mayaOff) onmessage()?.call(this, event);
        });
        this.addEventListener("close", fire);
        this.addEventListener("error", () => setTimeout(() => fire({ type: "close", code: 1006, reason: "", wasClean: false }), 0));
      }

      /** The fake hub's events, through the device's network. */
      mayaPass(name, handler, event) {
        if (name === "onopen" && this.mayaRefused) return this.drop(1006);
        if (this.mayaOff) {
          if (name === "onclose") this.mayaClosedWhileOff = event;
          return;
        }
        handler?.call(this, event);
      }

      send(data) {
        if (this.mayaOff) return;
        super.send(data);
      }
    };
    this.setTimeout = (fn, ms, ...args) => {
      if (this.dead) return { unref() {}, ref() {}, hasRef: () => false };
      const handle = globalThis.setTimeout(() => {
        this.timers.delete(handle);
        if (!this.dead && !this.frozen) fn(...args);
      }, ms);
      this.timers.add(handle);
      return handle;
    };
    this.setInterval = (fn, ms, ...args) => {
      if (this.dead) return { unref() {}, ref() {}, hasRef: () => false };
      const handle = globalThis.setInterval(() => {
        if (!this.dead && !this.frozen) fn(...args);
      }, ms);
      this.timers.add(handle);
      return handle;
    };
    this.clearTimeout = (handle) => {
      this.timers.delete(handle);
      globalThis.clearTimeout(handle);
    };
    this.clearInterval = (handle) => {
      this.timers.delete(handle);
      globalThis.clearInterval(handle);
    };
    this.observe = (event) => browser.run.observe({ ...event, scope: this.id, browser: browser.name });
    this.SharedWorker = undefined;
    this.Worker = undefined;
    this.self = undefined;
    this.listeners = new Map();
    this.globalThis = {
      navigator: this.navigator,
      addEventListener: (type, fn) => {
        const list = this.listeners.get(type) ?? [];
        list.push(fn);
        this.listeners.set(type, list);
      },
      removeEventListener: (type, fn) => this.listeners.set(type, (this.listeners.get(type) ?? []).filter((f) => f !== fn)),
    };
    Object.assign(this, extra);
    globalThis.__mayaScopes.set(this.id, this);
  }

  dispatch(type, event) {
    for (const fn of this.listeners.get(type) ?? []) fn(event);
  }

  /** The tab or worker died: timers, sockets, locks and ports go, without a goodbye. */
  kill() {
    if (this.dead) return;
    this.dead = true;
    for (const handle of this.timers) {
      globalThis.clearTimeout(handle);
      globalThis.clearInterval(handle);
    }
    this.timers.clear();
    for (const socket of this.sockets) {
      try {
        socket.close();
      } catch {
        // already closed
      }
    }
    this.browser.locks.dropClient(this.id);
    for (const fn of this.onKill) fn();
  }

  /** The page hangs: nothing of its own runs any more; it keeps its locks. */
  freeze() {
    this.frozen = true;
  }

  /** A port end that goes silent when its scope dies or hangs. */
  guard(port) {
    const scope = this;
    let handler = null;
    this.onKill.push(() => port.close());
    return {
      // As a MessagePort: messages wait in the port until a handler is set.
      set onmessage(fn) {
        handler = fn;
        port.onmessage = (event) => {
          if (!scope.dead && !scope.frozen) handler?.(event);
        };
      },
      get onmessage() {
        return handler;
      },
      postMessage(message, transfer) {
        if (!scope.dead && !scope.frozen) port.postMessage(message, transfer);
      },
      start() {
        port.start?.();
      },
      close() {
        port.close();
      },
    };
  }
}

/**
 * One browser profile. `run`: the run (observe, hub). Options: `sharedWorker` (default true),
 * `quotaBytes`.
 */
export class Browser {
  constructor(run, { name = "browser", sharedWorker = true, quotaBytes = 2_000_000_000 } = {}) {
    hooks();
    this.run = run;
    this.hub = run.hub;
    this.name = name;
    this.sharedWorker = sharedWorker;
    this.quotaBytes = quotaBytes;
    /** Bytes the origin keeps besides the journal's rows (another app's data, say). */
    this.otherUsage = 0;
    this.locks = new LockManager();
    this.idb = new FakeIndexedDB();
    this.tabs = [];
    this.workers = [];
    /** Every worker this profile ever ran, dead or alive: their counters stay readable. */
    this.allWorkers = [];
    this.shared = null;
    this.generation = 0;
  }

  usage() {
    let bytes = 0;
    for (const row of this.idb.rows()) bytes += row.bytes ?? 0;
    return bytes;
  }

  /** Loads a fresh instance of the engine's worker in a scope of its own. */
  async loadWorker(shared) {
    const scope = new Scope(this, shared ? "w" : "dw");
    if (shared) {
      scope.self = { SharedWorkerGlobalScope: true, onconnect: null, onmessage: null };
    } else {
      const { port1, port2 } = new MessageChannel();
      scope.tabPort = port1;
      const guarded = scope.guard(port2);
      scope.self = { onmessage: null, postMessage: (m, t) => guarded.postMessage(m, t) };
      guarded.onmessage = (event) => scope.self.onmessage?.(event);
      scope.onKill.push(() => port1.close());
    }
    const module = await import(`${WORKER}?scope=${scope.id}`);
    scope.coordinator = () => module.__mayaCoordinator;
    this.workers.push(scope);
    this.allWorkers.push(scope);
    return scope;
  }

  async start() {
    this.generation += 1;
    if (this.sharedWorker) this.shared = await this.loadWorker(true);
    return this;
  }

  /**
   * Opens a tab: imports the engine's page module in a scope of its own and calls
   * openShrutiBrowser with `options` (url and the defaults filled in).
   */
  async openTab(label, options = {}) {
    const tab = new Tab(this, label);
    let dedicated = null;
    if (!this.sharedWorker) dedicated = await this.loadWorker(false);
    const scope = new Scope(this, "t");
    tab.scope = scope;
    const browser = this;
    if (this.sharedWorker) {
      const worker = this.shared;
      scope.SharedWorker = class {
        constructor() {
          const { port1, port2 } = new MessageChannel();
          this.port = scope.guard(port1);
          const workerSide = worker.guard(port2);
          scope.onKill.push(() => port2.close());
          setTimeout(() => worker.self.onconnect?.({ ports: [workerSide] }), 0);
        }
      };
    } else {
      // A dedicated worker: as the browser's Worker, it has postMessage, onmessage and
      // terminate, and no close().
      scope.Worker = class {
        constructor() {
          const port = scope.guard(dedicated.tabPort);
          this.postMessage = (m, t) => port.postMessage(m, t);
          Object.defineProperty(this, "onmessage", { set: (fn) => (port.onmessage = fn), get: () => port.onmessage });
          this.terminate = () => dedicated.kill();
        }
      };
      scope.onKill.push(() => dedicated.kill());
      tab.dedicated = dedicated;
    }
    const engine = await import(`${BROWSER_INDEX}?scope=${scope.id}`);
    const run = this.run;
    tab.api = await engine.openShrutiBrowser({
      url: run.hub.url,
      transport: "ws",
      cutting: options.cutting ?? run.cutting,
      detector: options.detector,
      speakerSilentMs: options.speakerSilentMs,
      journal: options.journal === false ? false : { owner: options.owner ?? "person-a" },
      quota: options.quota,
      // Sankshep (the scenario's choice; off by default as in the package).
      ...(options.sankshep ?? run.sankshep ? { sankshep: options.sankshep ?? run.sankshep } : {}),
      onJournal: (event) => tab.note({ kind: "journal", event }),
      getToken: async () => ({ token: run.hub.token }),
      onGone: async (dictationId) => {
        const replacement = await run.hub.replacement(dictationId, options.profile ?? run.profile);
        tab.note({ kind: "gone", from: dictationId, to: replacement });
        return replacement;
      },
      onDropped: (dropped) => tab.note({ kind: "dropped", dropped }),
      onStorage: (status) => tab.note({ kind: "storage", status }),
    });
    tab.engine = engine;
    this.tabs.push(tab);
    browser.run.observe({ kind: "tabOpened", tab: label, browser: this.name });
    return tab;
  }

  /** Every tab and worker dies at once (a browser or OS restart); the journal stays. */
  async kill() {
    for (const tab of this.tabs) tab.crash("browserKilled");
    for (const worker of this.workers) worker.kill();
    this.closedTabs = [...(this.closedTabs ?? []), ...this.tabs];
    this.workers = [];
    this.tabs = [];
  }

  /** A browser or OS restart: everything dies, Web Locks with it; IndexedDB stays. */
  async restart() {
    await this.kill();
    this.locks = new LockManager();
    return this.start();
  }

  /**
   * The device goes offline without a word (out of range, the radio off): its open connections
   * pass nothing and the hub does not hear them go; new ones fail. `online()` ends them as the
   * device sees it then, and the client connects again.
   */
  offline() {
    this.isOffline = true;
    for (const socket of this.sockets()) socket.mayaOff = true;
  }

  online() {
    this.isOffline = false;
    for (const socket of this.sockets()) {
      if (!socket.mayaOff) continue;
      socket.mayaOff = false;
      const closed = socket.mayaClosedWhileOff;
      if (this.hub.kind === "real") {
        if (closed) socket.mayaFire?.(closed);
        else socket.close();
      } else if (closed) socket.onclose?.(closed);
      else socket.drop(1006);
    }
  }

  sockets() {
    const scopes = [...this.allWorkers, ...this.tabs.map((tab) => tab.scope)];
    return scopes.flatMap((scope) => [...(scope?.sockets ?? [])]);
  }

  /** Orphan rows: every row of the journal now. */
  rows() {
    return this.idb.rows();
  }

  /** Lets everything go at the end of a run. */
  close() {
    for (const tab of this.tabs) tab.scope?.kill();
    for (const worker of this.workers) worker.kill();
  }
}

/** One tab: its engine API, its dictation handles, what it saw, and its captures. */
export class Tab {
  constructor(browser, label) {
    this.browser = browser;
    this.label = label;
    this.notes = [];
    this.handles = [];
    this.captures = [];
    this.alive = true;
  }

  note(entry) {
    this.notes.push({ at: Date.now(), ...entry });
  }

  /** Wraps a dictation handle: every state, hub message and capture stop is noted. */
  watch(handle) {
    const tab = this;
    const log = { handle, states: [{ at: Date.now(), state: handle.state() }], messages: [], stops: [] };
    handle.onState((state) => log.states.push({ at: Date.now(), state, dictationId: handle.dictationId }));
    handle.onMessage((message) => {
      log.messages.push({ at: Date.now(), message, dictationId: handle.dictationId });
      tab.browser.run.observe({ kind: "hubMessage", tab: tab.label, dictationId: handle.dictationId, message });
    });
    handle.onCaptureStopped?.((why) => log.stops.push({ at: Date.now(), why }));
    log.resumes = [];
    handle.onResumeWanted?.(() => log.resumes.push({ at: Date.now() }));
    // Ison's marks the page heard (shruti-browser with Ison 1.4's marks).
    log.marks = [];
    handle.onCaptureMark?.((mark) => log.marks.push({ at: Date.now(), mark }));
    this.handles.push(log);
    return log;
  }

  async open(profile, role = "speaker") {
    return this.watch(await this.api.open(profile, role));
  }

  async attach(dictationId, role = "speaker") {
    return this.watch(await this.api.attach(dictationId, role));
  }

  /**
   * Speaks `samples` into `log`'s dictation through an Ison-style capture, `speed` times real
   * time, from sample `from` to `to`. `takeOver`: steal the speaker. `marks`: Ison 1.4's marks
   * on a schedule (see Capture); given, every frame carries its `segment`, as 1.4's do. Resolves
   * once the worker took the capture (or rejects with its refusal).
   */
  async speak(log, samples, { speed = 1, takeOver = false, from = 0, to = samples.length, endWhenDone = true, marks = null } = {}) {
    const sankshep = Boolean(this.browser.run.sankshep);
    const capture = new Capture(this, samples, { speed, from, to, endWhenDone, marks, sankshep });
    const { port1, port2 } = new MessageChannel();
    capture.attach(port1);
    this.captures.push(capture);
    const options = { stop: () => capture.stoppedByWorker() };
    try {
      if (takeOver) await log.handle.takeOver(port2, options);
      else await log.handle.speak(port2, options);
    } catch (error) {
      capture.halt("refused");
      throw error;
    }
    capture.start();
    return capture;
  }

  /** The renderer crashed: everything of the page stops, its locks go, no goodbye. */
  crash(why = "crashed") {
    if (!this.alive) return;
    this.alive = false;
    for (const capture of this.captures) capture.halt(why);
    this.scope.kill();
  }

  /** The renderer hangs: nothing of the page runs; its locks stay held. */
  hang() {
    for (const capture of this.captures) capture.halt("hung");
    this.scope.freeze();
  }

  /**
   * Page hide into the back/forward cache: the page's capture gives no frames while it is in
   * the cache; `show()` brings it back (`persisted`) and the capture goes on as the page left it.
   */
  hide() {
    this.scope.dispatch("pagehide", { persisted: true });
    for (const capture of this.captures) if (capture.live) capture.suspend(24 * 3_600_000);
  }

  show() {
    for (const capture of this.captures) if (capture.live && capture.suspendedUntil) capture.suspendedUntil = Date.now();
    this.scope.dispatch("pageshow", { persisted: true });
  }

  /** The tab closes as a page closes: its port is let go and its lock with it. */
  async close() {
    try {
      await this.api.close();
    } finally {
      this.alive = false;
      for (const capture of this.captures) capture.halt("closed");
      this.scope.kill();
    }
  }
}

/**
 * An Ison-style capture: frames of 20 ms on a port, `end` when the sound is over. With `marks`
 * (Ison 1.4): `[{ at, mark, lost?, pauseMs? }]`, in order. When `at` samples have gone, the frame
 * in hand ends there (it may be short: a frame never spans two segments), then the mark (a
 * `segment` mark numbers the next segment) at `atSample: at`; `lost` source samples are passed
 * over, never sent (a gap); `pauseMs` of wall time pass with no frame (a microphone lost).
 */
export class Capture {
  constructor(tab, samples, { speed, from, to, endWhenDone, marks = null, sankshep = false }) {
    /** Ison 1.5 with `sankshep`: it says it can encode, and answers encode requests (fake codec). */
    this.sankshep = sankshep;
    this.encoded = 0;
    this.tab = tab;
    this.samples = samples;
    this.speed = speed;
    this.from = from;
    this.to = to;
    this.endWhenDone = endWhenDone;
    this.marks = marks ? [...marks] : null;
    this.segment = 0;
    /** Source samples passed over by gaps: never captured. */
    this.skipped = 0;
    /** The marks sent, each with the source sample it fell at. */
    this.sentMarks = [];
    this.emitted = 0;
    /** Wall time each frame was handed over, by frame index (the audio clock as the page saw it). */
    this.frameTimes = [];
    this.live = false;
    this.ended = null;
    this.stopRequestedAt = null;
    this.stoppedAt = null;
    this.why = null;
    this.drained = false;
  }

  attach(port) {
    this.port = port;
    port.onmessage = ({ data }) => {
      if (data?.type === "drained") this.drained = true;
      else if (data?.type === "encode") this.encode(data);
    };
  }

  /** An encode request of the worker: the part's fake packets, as Ison's worker answers. */
  encode(request) {
    if (request.codec !== "opus" || !(request.pcm instanceof ArrayBuffer)) return;
    const pcm = new Int16Array(request.pcm);
    const event = this.sankshep
      ? { type: "encoded", id: request.id, atSample: request.atSample, codec: "opus", samples: pcm.length, preSkip: 0, packets: encodeFake(pcm) }
      : { type: "encoded", id: request.id, atSample: request.atSample, codec: "pcm", samples: pcm.length, preSkip: 0, packets: [], why: "off" };
    if (this.sankshep) this.encoded += 1;
    try {
      this.port.postMessage(event, event.packets);
    } catch {
      // the worker closed the port
    }
  }

  start() {
    this.live = true;
    this.startedAt = Date.now();
    if (this.sankshep) this.port.postMessage({ type: "sankshep", atSample: 0, codec: "opus", why: "available" });
    this.tick();
  }

  tick() {
    if (!this.live) return;
    const scope = this.tab.scope;
    if (scope.dead || scope.frozen) {
      this.halt(scope.dead ? "dead" : "hung");
      return;
    }
    if (this.suspendedUntil) {
      if (Date.now() < this.suspendedUntil) {
        this.timer = setTimeout(() => this.tick(), 10);
        return;
      }
      // The time asleep is not sound: the clock moves on without it.
      this.startedAt += Date.now() - this.suspendedFrom;
      this.suspendedUntil = null;
    }
    const due = Math.floor(((Date.now() - this.startedAt) * this.speed * RATE) / 1000);
    while (this.live && !this.suspendedUntil && this.emitted + this.skipped + FRAME <= Math.min(due, this.to - this.from)) {
      const next = this.marks?.[0];
      if (next && next.at < this.emitted + FRAME) {
        if (next.at > this.emitted) this.frame(next.at - this.emitted);
        this.markNow(this.marks.shift());
      } else this.frame();
    }
    if (this.suspendedUntil) {
      if (this.live) this.timer = setTimeout(() => this.tick(), 10);
      return;
    }
    if (this.live && this.from + this.emitted + this.skipped + FRAME > this.to) {
      // The last whole frame went: the rest (under a frame) is not captured, then the end.
      this.end();
      return;
    }
    if (this.live) this.timer = setTimeout(() => this.tick(), 10);
  }

  frame(length = FRAME) {
    const at = this.from + this.emitted + this.skipped;
    const pcm = this.samples.slice(at, at + length);
    if (length === FRAME) this.frameTimes.push(Date.now());
    const frame = { type: "frame", pcm: pcm.buffer, samples: length, sampleOffset: this.emitted };
    if (this.marks) frame.segment = this.segment;
    this.port.postMessage(frame, [pcm.buffer]);
    this.emitted += length;
  }

  /** A mark of the schedule, now: at the sample where the frames stand. */
  markNow({ mark, lost = 0, pauseMs = 0 }) {
    const ends = ["deviceChange", "micLost", "gap"].includes(mark.type);
    if (ends) this.segment += 1;
    const sent = { ...mark, atSample: this.emitted, ...(ends ? { segment: this.segment } : {}) };
    this.port.postMessage(sent);
    this.sentMarks.push({ mark: sent, source: this.from + this.emitted + this.skipped });
    this.skipped += lost;
    if (pauseMs > 0) this.suspend(pauseMs);
  }

  /** The capture ends as Ison's does: `end`, then the worker answers `drained`. */
  end() {
    if (!this.live) return;
    this.live = false;
    clearTimeout(this.timer);
    this.ended = Date.now();
    this.why = "ended";
    this.port.postMessage({ type: "end", sampleOffset: this.emitted });
  }

  /** No frames for `ms` (the OS suspended audio), then on as before, without a burst. */
  suspend(ms) {
    this.suspendedFrom = Date.now();
    this.suspendedUntil = Date.now() + ms;
  }

  /** The person stops the microphone (the host stops Ison's capture). */
  stop() {
    this.stopRequestedAt = Date.now();
    this.end();
  }

  /** A microphone failure, as Ison reports one. */
  fail(code) {
    if (!this.live) return;
    this.port.postMessage({ type: "error", code, sampleOffset: this.emitted });
    this.halt("failed");
  }

  /** The worker stopped taking this capture's sound: the page stops it (the microphone goes). */
  stoppedByWorker() {
    this.stoppedAt = Date.now();
    this.halt("stoppedByWorker");
  }

  halt(why) {
    if (this.why === null || this.live) this.why = why;
    this.live = false;
    clearTimeout(this.timer);
    setTimeout(() => {
      try {
        this.port?.close();
      } catch {
        // closed already
      }
    }, 50);
  }

  /** Samples handed to the worker. */
  get captured() {
    return this.emitted;
  }
}
