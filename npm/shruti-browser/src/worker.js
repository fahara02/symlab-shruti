// The shared worker: one per browser profile and origin. Every tab connects to it; it hosts the
// Coordinator with the browser's own pieces: Web Locks for the microphone and for knowing a tab
// is gone, IndexedDB for the device journal, Ison's consumeCapture for sound.

import { consumeCapture } from "@fhr-den/symlab-ison";
import { connect } from "@fhr-den/symlab-shruti-client";
import { Coordinator } from "./coordinator.js";
import { IdbMarker, IdbStore } from "./idb-store.js";
import { Journal } from "./journal.js";
import { Quota } from "./quota.js";

let coordinator = null;
let journalOwner = null;
const dropped = [];

/**
 * An exclusive Web Lock held until released. `steal` takes it from its holder, whose `lost` is
 * called (its request is aborted). Not stolen and already held: rejects.
 */
function exclusive(name, steal, lost) {
  return new Promise((resolve, reject) => {
    navigator.locks
      .request(name, steal ? { steal: true } : { ifAvailable: true }, (lock) => {
        if (!lock) {
          reject(new Error("held"));
          return undefined;
        }
        return new Promise((release) => resolve(release));
      })
      .catch(() => lost());
  });
}

const micLock = (steal, source, lost) => exclusive(`shruti:v1:mic:${source}`, steal, lost);
/** Resolves when a dictation's speaker lock is free (its holder went); takes and frees it at once. */
const watchSpeaker = (dictationId) => navigator.locks.request(`shruti:v1:speaker:${dictationId}`, () => undefined);
/** Whether another worker holds a dictation's speaker lock now. */
const speakerHeld = async (dictationId) => {
  const { held = [] } = await navigator.locks.query();
  return held.some((lock) => lock.name === `shruti:v1:speaker:${dictationId}`);
};
const speakerLock = (dictationId, steal, lost) => exclusive(`shruti:v1:speaker:${dictationId}`, steal, lost);
/**
 * A dictation's writer lock, held by its capture until its last rows are kept: the next speaker
 * of this browser waits for it before it reads the journal (see handover.js).
 */
const writerLock = (dictationId) =>
  new Promise((resolve, reject) => {
    navigator.locks.request(`shruti:v1:writer:${dictationId}`, () => new Promise((release) => resolve(release))).catch(reject);
  });

/** Resolves when the tab's own lock comes free: the tab closed or crashed. */
function tabGone(tabId) {
  return navigator.locks.request(`shruti:v1:tab:${tabId}`, () => undefined);
}

function journalFor(config) {
  if (!config.journal) return null;
  const store = new IdbStore(config.journal.name);
  return new Journal(
    store,
    // The host key, when given, only opens rows an older version sealed under it.
    { owner: config.journal.owner, key: config.key ? async () => config.key : undefined, bytesMax: config.journal.bytesMax, ageMaxMs: config.journal.ageMaxMs },
    {
      marker: new IdbMarker(`${store.name}-marker`),
      onWriteFailed: (failure) => coordinator?.storage({ risk: "writeFailed", code: failure.code }),
      onDropped: (d) => {
        dropped.push(d);
        coordinator?.stats && (coordinator.stats.partsDropped += d.parts);
        for (const tabId of coordinator?.tabs.keys() ?? []) coordinator.post(tabId, { t: "dropped", dropped: d });
      },
    },
  );
}

/** The room the browser gives this origin; asked in the worker, persistence asked by the page. */
function quotaFor(config) {
  if (!config.journal || !navigator.storage?.estimate) return null;
  return new Quota({ estimate: () => navigator.storage.estimate(), persisted: config.persisted ?? null, ...(config.quota ?? {}) });
}

/** A journal opened: rows the browser evicted and recordings whose key is lost are told once. */
function openJournal(journal) {
  journal?.openJournal().catch((error) => coordinator?.storage({ risk: "writeFailed", code: error?.code ?? "open" }));
}

function start(config) {
  coordinator = new Coordinator({
    connect,
    url: config.url,
    transport: config.transport ?? "ws",
    cutting: config.cutting,
    detector: config.detector ?? {},
    journal: journalFor(config),
    quota: quotaFor(config),
    quotaEveryMs: config.quota?.everyMs,
    reportLost: config.journal?.reportLost !== false,
    micLock,
    speakerLock,
    watchSpeaker,
    speakerHeld,
    writerLock,
    tabGone,
    consume: (port, onEvent) => consumeCapture(port, onEvent),
    now: () => performance.now(),
    speakerSilentMs: config.speakerSilentMs,
    handOver: config.handOver !== false,
    // Older hubs refuse a cut or discard that says `segment`: false sends none (the bridge).
    segmentMarks: config.segmentMarks !== false,
    every: (ms, work) => setInterval(() => work().catch(() => {}), ms),
    cancelEvery: (timer) => clearInterval(timer),
    nadi: config.nadi ?? {},
    // Sankshep, the compressed path: off unless the page asked (and the hub and Ison can).
    sankshep: config.sankshep ?? false,
  });
  journalOwner = config.journal ? config.journal.owner : null;
  const journal = coordinator.env.journal;
  openJournal(journal);
  coordinator.env.quota?.refresh();
  if (journal) {
    journal.expire().catch(() => {});
    setInterval(() => journal.expire().catch(() => {}), 600_000);
  }
}

/** A tab joins (`init`) or speaks; `post` answers it. Shared by both ways of hosting the worker. */
function fromTab(state, data, post) {
  if (data?.t === "init") {
    if (!coordinator) start(data.config);
    else if (data.config.journal && data.config.journal.owner !== journalOwner) {
      // Another person signed in: the journal is theirs from now on; the rows of the one
      // before stay sealed under that person's wrapping key, unreadable here.
      coordinator.useJournal(journalFor(data.config));
      journalOwner = data.config.journal.owner;
      openJournal(coordinator.env.journal);
    }
    state.tabId = data.tabId;
    coordinator.addTab(state.tabId, post);
    post({ t: "ready" });
    return;
  }
  if (state.tabId === null) return;
  coordinator.fromTab(state.tabId, data);
}

// As a shared worker: one port per tab.
self.onconnect = (event) => {
  const port = event.ports[0];
  const state = { tabId: null };
  port.onmessage = ({ data }) => fromTab(state, data, (message) => port.postMessage(message));
  port.start();
};

// As a dedicated worker, one per tab, where there is no SharedWorker (Chrome on Android): the
// tab is its only client; the speaker and the microphone are Web Locks shared by every tab.
if (!("SharedWorkerGlobalScope" in self)) {
  const state = { tabId: null };
  self.onmessage = ({ data }) => fromTab(state, data, (message) => self.postMessage(message));
}
