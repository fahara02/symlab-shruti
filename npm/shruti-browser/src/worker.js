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

function micLock(steal) {
  return new Promise((resolve, reject) => {
    navigator.locks
      .request("shruti:mic", steal ? { steal: true } : { ifAvailable: true }, (lock) => {
        if (!lock) {
          reject(new Error("held"));
          return undefined;
        }
        return new Promise((release) => resolve(release));
      })
      .catch(() => {
        // Stolen by another worker of this device: its dictation took the microphone.
        if (coordinator?.mic) coordinator.mic.pause().catch(() => {});
      });
  });
}

/** Resolves when the tab's own lock comes free: the tab closed or crashed. */
function tabGone(tabId) {
  return navigator.locks.request(`shruti:tab:${tabId}`, () => undefined);
}

function journalFor(config) {
  if (!config.journal) return null;
  return new Journal(
    new IdbStore(config.journal.name),
    { owner: config.journal.owner, key: async () => config.key, bytesMax: config.journal.bytesMax, ageMaxMs: config.journal.ageMaxMs },
    {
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
    tabGone,
    consume: (port, onEvent) => consumeCapture(port, onEvent),
    now: () => performance.now(),
  });
  journalOwner = config.journal ? config.journal.owner : null;
  const journal = coordinator.env.journal;
  if (journal) {
    journal.expire().catch(() => {});
    setInterval(() => journal.expire().catch(() => {}), 600_000);
  }
}

self.onconnect = (event) => {
  const port = event.ports[0];
  let tabId = null;
  port.onmessage = ({ data }) => {
    if (data?.t === "init") {
      if (!coordinator) start(data.config);
      else if (data.config.journal && data.config.journal.owner !== journalOwner) {
        // Another person signed in: the journal is theirs from now on; the rows of the one
        // before stay sealed under that person's key, unreadable here.
        coordinator.env.journal = journalFor(data.config);
        journalOwner = data.config.journal.owner;
      }
      tabId = data.tabId;
      coordinator.addTab(tabId, (message) => port.postMessage(message));
      port.postMessage({ t: "ready" });
      return;
    }
    if (tabId !== null) coordinator.fromTab(tabId, data);
  };
  port.start();
};
