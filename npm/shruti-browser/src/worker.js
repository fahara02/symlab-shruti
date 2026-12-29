// The shared worker: one per browser profile and origin. Every tab connects to it; it hosts the
// Coordinator with the browser's own pieces: Web Locks for the microphone and for knowing a tab
// is gone, IndexedDB for the device journal, Ison's consumeCapture for sound.

import { consumeCapture } from "@fhr-den/symlab-ison";
import { connect } from "@fhr-den/symlab-shruti-client";
import { Coordinator } from "./coordinator.js";
import { IdbStore } from "./idb-store.js";
import { Journal } from "./journal.js";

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

/** Resolves when the tab's own lock comes free: the tab closed or crashed. */
function tabGone(tabId) {
  return navigator.locks.request(`shruti:v1:tab:${tabId}`, () => undefined);
}

function journalFor(config) {
  if (!config.journal) return null;
  return new Journal(
    new IdbStore(config.journal.name),
    { owner: config.journal.owner, key: async () => config.key, bytesMax: config.journal.bytesMax, ageMaxMs: config.journal.ageMaxMs },
    {
      onWriteFailed: (failure) => coordinator?.storage({ risk: "writeFailed", code: failure.code }),
      onDropped: (d) => {
        dropped.push(d);
        coordinator?.stats && (coordinator.stats.partsDropped += d.parts);
        for (const tabId of coordinator?.tabs.keys() ?? []) coordinator.post(tabId, { t: "dropped", dropped: d });
      },
    },
  );
}

function start(config) {
  coordinator = new Coordinator({
    connect,
    url: config.url,
    transport: config.transport ?? "ws",
    cutting: config.cutting,
    detector: config.detector ?? {},
    journal: journalFor(config),
    micLock,
    speakerLock,
    watchSpeaker,
    speakerHeld,
    tabGone,
    consume: (port, onEvent) => consumeCapture(port, onEvent),
    now: () => performance.now(),
    speakerSilentMs: config.speakerSilentMs,
    every: (ms, work) => setInterval(() => work().catch(() => {}), ms),
  });
  journalOwner = config.journal ? config.journal.owner : null;
  const journal = coordinator.env.journal;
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
      // before stay sealed under that person's key, unreadable here.
      coordinator.env.journal = journalFor(data.config);
      journalOwner = data.config.journal.owner;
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
