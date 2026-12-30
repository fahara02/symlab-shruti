// Handing a dictation's speaker from one worker or device to another without losing a sample or
// writing one part number twice. Where there is no SharedWorker each tab has its own worker; the
// device journal (IndexedDB) and the Web Locks are shared by all of them, the hub by every device.
//
// - A capture holds the dictation's writer lock until its last rows are kept; the next speaker on
//   this device takes it first, so it never reads the journal before the one it replaced is done.
// - The next speaker sends what the journal keeps for the dictation (the rows of the worker it
//   replaced too) before its own sound, and numbers its parts after them and after the parts the
//   hub has seen (its welcome says where to go on): two speakers never share a part number.
// - A browser whose speaker session the hub closed (another worker or device took over) joins
//   again as an editor: it keeps seeing the dictation, and its rows of the parts the hub finishes
//   go.
// - When the speaker worker of this device goes, a speaker tab's worker sends the rows it left.
// - Across devices the hub leads (`handingOver`): the speaker taken over stops, sends the rest of
//   what it kept, joins as an editor and leaves its speaker session; only then is the new speaker
//   welcomed. When it could not do that in time (offline, frozen) the hub holds its parts, and it
//   comes back with its lease to send them.

import { coded } from "./dictation.js";

/** The longest a new speaker waits for the capture it replaced to keep its last rows. */
const WRITER_WAIT_MS = 2_000;
/**
 * How often a worker looks whether another worker took the speaker lock it watches for: often
 * at first (a takeover takes it at once, and may let it go soon), then seldom.
 */
const HELD_POLL_FIRST_MS = 40;
const HELD_POLL_FIRST_COUNT = 50;
const HELD_POLL_MS = 250;
/** Tries to become the hub's speaker after the speaker worker went (the hub may not know yet). */
const ADOPT_TRIES = 6;
const ADOPT_RETRY_MS = 300;

/** The longest a browser handing over waits for the hub to answer what it sent. */
const DRAIN_WAIT_MS = 5_000;
const DRAIN_POLL_MS = 20;

/** A pause; `background`: it does not keep a Node.js process alive (a watch may last long). */
const sleep = (ms, background = false) =>
  new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    if (background) timer?.unref?.();
  });

/**
 * Before a capture: the hub must let this browser speak. With another device (or worker) holding
 * the hub's speaker, a plain speak is refused as `speakerElsewhere`; `steal` ("use it here") asks
 * the hub to take the speaker over. A session that is not the speaker's is raised to it.
 */
export async function speakerSession(d, steal) {
  if (d.hubSpeakerElsewhere && !steal) throw coded("speakerElsewhere", "another device or tab speaks into this dictation");
  if (d.session && d.sessionRole === "speaker" && !d.hubSpeakerElsewhere) return;
  d.hubSpeakerElsewhere = false;
  await d.ensureSession(undefined, steal);
  if (d.hubSpeakerElsewhere || d.sessionRole !== "speaker") throw coded("speakerElsewhere", "another device or tab speaks into this dictation");
}

/**
 * Takes the dictation's writer lock for a capture; waits (bounded) while the capture it replaced
 * keeps its last rows. Resolves with its release.
 */
export async function takeWriter(env, id) {
  if (!env.writerLock || id === null) return () => {};
  let late = false;
  const granted = env.writerLock(id).then(
    (release) => {
      if (late) release();
      return release;
    },
    () => null,
  );
  const release = await Promise.race([granted, sleep(WRITER_WAIT_MS).then(() => null)]);
  if (release) return release;
  late = true;
  return () => {};
}

/**
 * Before a capture, or once this worker adopted the dictation: what the device journal keeps for
 * it (the rows of a worker this one replaced, or of one that went) is sent first, and the parts
 * go on after it. `closeOpen`: a part with kept sound and no cut (its capture went with its
 * worker) is cut where its kept sound ends.
 */
export async function catchUp(d, closeOpen = false) {
  if (!d.env.journal?.tail || d.id === null) return;
  const tail = await d.tailOfJournal({ closeOpen });
  if (tail) await d.resync(() => d.replayAll());
}

/** The rows the journal keeps for a dictation now, read again from the store (other workers write it too). */
async function keptRows(journal, id) {
  const rows = await journal.locked(() => journal.meta(true));
  return rows.filter((r) => r.owner === journal.owner && r.dictationId === id && r.kind !== "lost" && !journal.isDone(id, r.part));
}

/**
 * The hub closed this browser's speaker session (another worker or device took over): it joins
 * again as an editor, so it goes on seeing the dictation and the rows of the parts the hub
 * finishes go from its journal.
 */
export async function rejoinAsEditor(d) {
  if (d.ended || d.id === null) return;
  const previous = d.session;
  d.hubSpeakerElsewhere = true;
  d.sessionRole = "editor";
  try {
    d.session = await d.connectAs({ kind: "attach", dictationId: d.id, role: "editor", receivedSeq: previous?.lastSeq ?? 0 }, "editor");
  } catch {
    // Offline or refused: the next speak() or takeover connects again.
  }
  previous?.close?.().catch(() => {});
  d.changed();
}

/**
 * The hub asks this browser to hand the speaker over (`handingOver`): another device takes it, or
 * this browser came back to send what the hub held for it. The capture stops, its open part cut
 * and kept; everything kept that the hub has not finished is sent; once the hub has answered all
 * of it, this browser joins as an editor and leaves its speaker session, which tells the hub it
 * is done. Cut short by the hub (`replaced` meanwhile), it comes back with its lease.
 */
export async function handOver(d) {
  if (d.handingOver || d.ended) return;
  d.handingOver = true;
  d.cutShort = false;
  try {
    if (d.capture && d.tabs.has(d.capture.tabId)) d.tabs.get(d.capture.tabId).replaced = true;
    await d.stopCapture("replaced");
    d.hubSpeakerElsewhere = true;
    await d.resync(() => d.replayAll()).catch(() => {});
    const until = Date.now() + DRAIN_WAIT_MS;
    while ((d.outbox.length > 0 || d.out > 0 || d.resyncing) && Date.now() < until && !d.cutShort) await sleep(DRAIN_POLL_MS);
  } finally {
    d.handingOver = false;
  }
  d.watchForSpeakerGone();
  if (d.cutShort) {
    d.cutShort = false;
    await comeBack(d);
  } else await rejoinAsEditor(d);
}

/**
 * The hub replaced this browser's speaker before it sent everything: when it keeps rows of the
 * dictation, it attaches again as the speaker with its lease, and the hub (which holds those
 * parts for it) takes them and asks it to hand over; otherwise, or when refused, it joins as an
 * editor.
 */
export async function comeBack(d) {
  const previous = d.session;
  if (d.ended || d.id === null) return;
  if (!previous?.lease || d.env.handOver === false || !(await d.keptHere())) return rejoinAsEditor(d);
  d.hubSpeakerElsewhere = true;
  try {
    d.session = await d.connectAs({ kind: "attach", dictationId: d.id, role: "speaker", receivedSeq: previous.lastSeq ?? 0, lease: previous.lease }, "speaker");
    d.sessionRole = "speaker";
  } catch {
    return rejoinAsEditor(d);
  }
  previous.close?.().catch(() => {});
  d.changed();
}

/**
 * Resolves when another worker of this browser held the dictation's speaker lock and let it go.
 * A lock free now (the thief has not taken it yet, or the speaker is on another device) is
 * watched for until a worker holds it: free is not the same as gone.
 */
export async function watchHeld(env, id, stillWatching) {
  for (;;) {
    if (env.speakerHeld) {
      // First a beat: this worker's own lock, just let go, is free only once its release ran.
      let polls = 0;
      do {
        await sleep(polls < HELD_POLL_FIRST_COUNT ? HELD_POLL_FIRST_MS : HELD_POLL_MS, true);
        polls += 1;
        if (!stillWatching()) return;
      } while (!(await env.speakerHeld(id)));
    }
    try {
      await env.watchSpeaker(id);
      return;
    } catch {
      // Taken from under the watch (a takeover steals it): watched again.
      if (!env.speakerHeld || !stillWatching()) return;
    }
  }
}

/**
 * The speaker worker of this browser went (its tab closed or crashed) and may have left rows the
 * hub has not finished: a worker with a speaker tab of the dictation becomes the hub's speaker
 * (once the hub let the old one go) and sends them, then numbers on after them. Its tabs keep
 * showing speakerGone: nothing is captured until one speaks.
 */
export async function adopt(d) {
  const journal = d.env.journal;
  // A speak or takeover of this worker is connecting: it is the speaker to be, not a gone one.
  if (!journal?.locked || !d.env.speakerLock || d.ended || d.capture || d.connecting || d.id === null) return;
  if (![...d.tabs.values()].some((tab) => tab.role === "speaker")) return;
  // The gone capture's last rows are kept first (it lets the speaker lock go before them).
  const releaseWriter = await takeWriter(d.env, d.id);
  try {
    await adoptKept(d, journal);
  } finally {
    releaseWriter();
  }
}

async function adoptKept(d, journal) {
  // Rows the gone worker left of parts the hub has finished (this worker heard them end, but
  // knew nothing of those rows then) go now; only the others are sent again.
  await journal.heal?.(d.id);
  if (d.capture || (await keptRows(journal, d.id)).length === 0) return;
  // The gone capture's open part will get no cut from it: it is cut where its kept sound ends
  // (while no worker holds the speaker, so no capture may still own it).
  await d.tailOfJournal?.({ closeOpen: true });
  let release;
  try {
    release = await d.env.speakerLock(d.id, false, () => {});
  } catch {
    return; // another worker adopts it, or speaks
  }
  try {
    for (let tried = 0; tried < ADOPT_TRIES && !d.ended && !d.capture; tried += 1) {
      if (tried > 0) await sleep(ADOPT_RETRY_MS);
      if (d.connecting) return;
      d.hubSpeakerElsewhere = false;
      await d.ensureSession().catch(() => {});
      if (d.sessionRole === "speaker" && !d.hubSpeakerElsewhere) {
        await catchUp(d);
        return;
      }
    }
  } finally {
    release();
    d.changed();
  }
}
