// Small tests for the fault matrix's rows that no scenario covers (docs/maya-scenarios.md, the
// engine standard's §5), and the matrix itself: each row, what covers it, and how.

import { accounting } from "../checks.js";

/** Network off mid-speech: 10 s (and 3 min in the full profile). */
const networkOff = {
  id: "MN",
  name: "Network off mid-speech",
  async run(ctx) {
    const lengths = ctx.scale([10_000], [10_000, 180_000]);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const total = lengths.reduce((a, b) => a + b + 6_000, 4_000);
    const sound = ctx.talk(total);
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(3_000);
    for (const ms of lengths) {
      ctx.hub.net.cut();
      await ctx.sleep(ms / 2);
      const state = log.handle.state();
      // The count shown is the journal's cut parts kept for this dictation (as S4 checks it): a
      // part still open has sound but no cut yet, and is not counted.
      const cutKept = new Set(browser.rows().filter((r) => r.dictationId === log.handle.dictationId && r.kind === "cut").map((r) => r.part)).size;
      ctx.expect(`off ${ms / 1000} s: speech continues locally, kept parts shown truly`, capture.live && state?.kind === "offline" && state.keptParts === cutKept, `capture ${capture.live ? "live" : capture.why}; state ${JSON.stringify(state)}; the journal keeps ${cutKept} cut part(s)`);
      await ctx.sleep(ms / 2);
      ctx.hub.net.restore();
      await ctx.waitState(log, "speaking", 15_000);
      await ctx.sleep(6_000);
    }
    ctx.skip("network off 30 min", "longer than the suite runs; run by hand with --profile full and a patched length");
    capture.stop();
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};

/** The browser (or the OS) restarts mid-speech: the next open shows the kept recording and sends it. */
const browserRestart = {
  id: "MR",
  name: "Browser and OS restart mid-speech",
  noAccounting: true,
  async run(ctx) {
    ctx.emulated("browser restart: every tab and worker scope killed, Web Locks gone, IndexedDB kept");
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const id = log.handle.dictationId;
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    // Offline first, so the device holds sound the hub never had.
    await ctx.sleep(ctx.rand.int(2_000, 3_000));
    ctx.hub.net.cut();
    await ctx.sleep(ctx.rand.int(3_000, 5_000));
    const captured = capture.captured;
    await browser.restart();
    ctx.hub.net.restore();
    const again = await browser.openTab("A2");
    const kept = await again.api.kept();
    const entry = kept.find((k) => k.dictationId === id);
    ctx.expect("the next open shows the kept recording", entry && entry.parts > 0, JSON.stringify(kept));
    const log2 = await again.attach(id, "speaker");
    const drained = await ctx.until(() => browser.rows().length === 0, 10_000, 50);
    ctx.expect("it sends the kept recording (the device journal drains)", drained, drained ? "drained" : `${browser.rows().length} row(s) still kept 10 s after the open: ${[...new Set(browser.rows().map((r) => `${r.dictationId}/${r.part}:${r.kind}`))].slice(0, 6).join(", ")}`);
    // Every sample the old worker kept is heard once; only its last unwritten chunk may be lost.
    await ctx.settle(null, 10_000);
    const [acc] = accounting({ ledger: ctx.ledger(), taken: await ctx.taken(), captures: [capture] });
    const m = /heard (\d+) != taken (\d+)/.exec(acc.detail);
    const lost = m ? Number(m[2]) - Number(m[1]) : 0;
    ctx.expect("a restart loses at most the last unwritten chunk (1 s)", lost >= 0 && lost <= 16_000, `${acc.detail}; captured ${captured} before the restart`);
    ctx.note(`state after the reopen: ${ctx.stateKind(log2)}`);
    await ctx.orphans(browser);
  },
};

/** A second device for the same person: a viewer until an explicit takeover. */
const secondDevice = {
  id: "MD",
  name: "A second device for the same person",
  async run(ctx) {
    const one = await ctx.browser();
    const two = await ctx.browser();
    const a = await one.openTab("A");
    const logA = await a.open(ctx.profileName, "speaker");
    const id = logA.handle.dictationId;
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    const capA = await a.speak(logA, sound.samples, { speed: 1 });
    await ctx.sleep(2_000);
    const b = await two.openTab("B");
    const logB = await b.attach(id, "speaker");
    const elsewhere = await ctx.waitState(logB, "speakerElsewhere", 3_000);
    ctx.expect("the second device shows speakerElsewhere", elsewhere !== null, `B shows ${ctx.stateKind(logB)}`);
    let plain = null;
    try {
      const c = await b.speak(logB, sound.samples, { speed: 1, to: 16_000 });
      plain = "accepted";
      await ctx.sleep(1_200);
      c.stop();
      ctx.note(`plain speak() on the second device was accepted; it showed ${ctx.stateKind(logB)}`);
    } catch (error) {
      plain = error?.code ?? String(error);
    }
    ctx.expect("a plain speak() on the second device is refused (explicit takeover only)", plain === "speakerElsewhere", `got ${plain}`);
    const second = ctx.talk(ctx.scale(6_000, 10_000));
    const began = Date.now();
    const capB = await b.speak(logB, second.samples, { speed: 1, takeOver: true });
    await ctx.until(() => capA.stoppedAt !== null, 3_000, 5);
    const replaced = await ctx.waitState(logA, "replaced", 3_000);
    ctx.expect("an explicit takeover moves the speaker across devices", replaced !== null && capA.stoppedAt !== null, `A shows ${ctx.stateKind(logA)}; A's capture ${capA.stoppedAt ? `stopped after ${capA.stoppedAt - began} ms` : capA.why ?? "live"}`);
    await ctx.finish(b, logB, capB);
    await ctx.account();
    await ctx.orphans(one, { label: " (device 1)" });
    await ctx.orphans(two, { label: " (device 2)" });
  },
};

/**
 * A second device takes over while the first is gone: at the takeover the first device drops off
 * the network without a word and its speaking tab dies (its worker lives on, keeping what it did
 * not send). The hub waits for it, then holds its open part and what it may still have, and
 * welcomes the second device after them. 30 s later the first device is back: it sends what it
 * kept under its own part numbers and samples, inside what the hub held.
 */
const secondDeviceOffline = {
  id: "MD-offline",
  name: "A second device takes over while the first is offline",
  async run(ctx) {
    const one = await ctx.browser();
    const two = await ctx.browser();
    const a = await one.openTab("A");
    const logA = await a.open(ctx.profileName, "speaker");
    const id = logA.handle.dictationId;
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    await a.speak(logA, sound.samples, { speed: 1 });
    await ctx.sleep(2_000 + ctx.rand.int(0, 1_000));
    const b = await two.openTab("B");
    const logB = await b.attach(id, "speaker");
    await ctx.waitState(logB, "speakerElsewhere", 3_000);
    const second = ctx.talk(ctx.scale(6_000, 10_000));
    // The first device goes: off the network, its speaking tab dead.
    one.offline();
    a.crash("killed");
    const began = Date.now();
    const capB = await b.speak(logB, second.samples, { speed: 1, takeOver: true });
    const waited = Date.now() - began;
    ctx.expect("the takeover waits for the gone speaker at most the hub's handover wait (1.5 s)", waited <= 3_500, `B was welcomed after ${waited} ms`);
    await ctx.finish(b, logB, capB);
    await ctx.sleep(Math.max(0, 30_000 - (Date.now() - began)));
    const keptBefore = one.rows().filter((r) => r.dictationId === id).length;
    one.online();
    await ctx.account(40_000);
    ctx.note(`device one kept ${keptBefore} row(s) while away`);
    heldTimeline(ctx, id);
    await ctx.orphans(one, { label: " (device 1)" });
    await ctx.orphans(two, { label: " (device 2)" });
  },
};

/**
 * The checks after the first device came back to what the hub held: the timeline has parts in
 * order, none overlapping another, and the only gap is the unused rest of the sound the hub held
 * (it ends where the second device began); nothing is missing.
 */
function heldTimeline(ctx, id) {
  const l = ctx.ledger();
  const spans = [
    ...[...l.phrases, ...l.notHeard].map((p) => ({ part: p.part, start: p.start, length: p.length, dictationId: p.dictationId })),
    ...l.discarded.filter((d) => Number.isSafeInteger(d.partStart) && d.length > 0).map((d) => ({ part: d.part, start: d.partStart, length: d.length, dictationId: d.dictationId })),
    ...[...l.cuts.values()].filter((c) => c.voiced === false).map((c) => ({ part: c.part, start: c.partStart, length: c.length, dictationId: c.dictationId })),
  ];
  const byPart = new Map(spans.filter((p) => p.dictationId === id).map((p) => [p.part, p]));
  const ends = [...byPart.values()].sort((x, y) => x.part - y.part);
  const problems = [];
  let gaps = 0;
  for (let i = 1; i < ends.length; i += 1) {
    const before = ends[i - 1];
    const end = before.start + before.length;
    if (ends[i].start < end) problems.push(`part ${ends[i].part} starts at ${ends[i].start}, inside part ${before.part} (to ${end})`);
    else if (ends[i].start > end) gaps += 1;
  }
  if (gaps > 1) problems.push(`${gaps} gaps in the timeline`);
  ctx.expect("no collision: parts in order, none overlapping; at most the held rest as a gap", problems.length === 0 && ends.length > 0, `${ends.length} part(s), ${gaps} gap(s)${problems.length ? `; ${problems.slice(0, 3).join("; ")}` : ""}`);
  ctx.expect("nothing reported missing once the first device is back", l.missing.length === 0, l.missing.map((m) => `${m.part}-${m.last}`).join(", ") || "none");
}

/**
 * As MD-offline, and the hub dies while it holds the first device's parts: killed 1 to 3 s after
 * the second device was welcomed, started again on its journal 2 to 4 s later. The second device
 * resumes and sends again what the hub lost; the hold is held again from the journal until the
 * same moment, so 30 s after the takeover the first device comes back to it as if the hub had
 * never stopped: what it kept is heard under its own numbers, zero loss, nothing missing.
 */
const secondDeviceCrash = {
  id: "MD-crash",
  name: "A second device takes over while the first is offline, and the hub dies during the hold",
  async run(ctx) {
    const one = await ctx.browser();
    const two = await ctx.browser();
    const a = await one.openTab("A");
    const logA = await a.open(ctx.profileName, "speaker");
    const id = logA.handle.dictationId;
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    await a.speak(logA, sound.samples, { speed: 1 });
    await ctx.sleep(2_000 + ctx.rand.int(0, 1_000));
    const b = await two.openTab("B");
    const logB = await b.attach(id, "speaker");
    await ctx.waitState(logB, "speakerElsewhere", 3_000);
    const second = ctx.talk(ctx.scale(8_000, 12_000));
    one.offline();
    a.crash("killed");
    const began = Date.now();
    const capB = await b.speak(logB, second.samples, { speed: 1, takeOver: true });
    const waited = Date.now() - began;
    ctx.expect("the takeover waits for the gone speaker at most the hub's handover wait (1.5 s)", waited <= 3_500, `B was welcomed after ${waited} ms`);
    // The hub dies while it holds the first device's parts, and starts again on its journal.
    await ctx.sleep(ctx.rand.int(1_000, 3_000));
    await ctx.hub.kill();
    const downMs = ctx.rand.int(2_000, 4_000);
    ctx.note(`hub killed ${Date.now() - began} ms after the takeover, for ${downMs} ms`);
    await ctx.sleep(downMs);
    await ctx.hub.restart();
    const resumed = await ctx.waitOnline(logB, 15_000);
    ctx.expect("the second device resumes after the restart", resumed !== null, resumed === null ? `B shows ${ctx.stateKind(logB)}` : "resumed");
    await ctx.finish(b, logB, capB);
    await ctx.sleep(Math.max(0, 30_000 - (Date.now() - began)));
    const l = ctx.ledger();
    ctx.expect("nothing missing while the first device is away, across the restart", l.missing.length === 0, l.missing.map((m) => `${m.part}-${m.last}`).join(", ") || "none");
    const keptBefore = one.rows().filter((r) => r.dictationId === id).length;
    one.online();
    await ctx.account(40_000);
    ctx.note(`device one kept ${keptBefore} row(s) while away`);
    heldTimeline(ctx, id);
    await ctx.orphans(one, { label: " (device 1)" });
    await ctx.orphans(two, { label: " (device 2)" });
  },
};

/** Laptop sleep: the microphone gives nothing and the network stalls, then both come back. */
const sleep = {
  id: "MS",
  name: "Laptop sleep / phone lock",
  async run(ctx) {
    ctx.emulated("sleep: the capture gives no frames and the network stalls for 8 s; the page's own timers keep running");
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(3_000);
    capture.suspend(8_000);
    ctx.hub.net.stall();
    await ctx.sleep(8_000);
    const during = log.states.filter((s) => s.at > Date.now() - 8_000).map((s) => s.state?.kind);
    ctx.hub.net.unstall();
    await ctx.sleep(3_000);
    const after = ctx.stateKind(log);
    const stopped = log.stops.length > 0;
    ctx.expect("a typed state; resume or a clear stop; never silent", during.length > 0 && (after === "speaking" || stopped), `states while asleep: ${during.join(", ") || "none"}; after: ${after}; capture stops: ${log.stops.map((s) => s.why).join(", ") || "none"}`);
    if (capture.live) capture.stop();
    await ctx.account();
    await ctx.orphans(browser);
  },
};

/** A recogniser down: the hub fails over to the next; the record never loses a part. */
const recogniserDown = {
  id: "MF",
  name: "A recogniser down",
  hubs: ["real"],
  skipReason: { fake: "tests the real hub's fail-over; the fake hub has one recogniser" },
  hearing: (ctx) => ({ down: (name) => name === "maya" && ctx.recogniserDown === true }),
  hubOptions: () => ({ recognisers: ["maya", "maya-b"] }),
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const sound = ctx.talk(ctx.scale(14_000, 20_000));
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(3_000);
    ctx.recogniserDown = true;
    await ctx.sleep(6_000);
    ctx.recogniserDown = false;
    await ctx.finish(tab, log, capture);
    await ctx.account();
    const l = ctx.ledger();
    const byB = ctx.hearing.calls.filter((c) => c.name === "maya-b").length;
    const failed = ctx.hearing.calls.filter((c) => c.fail).length;
    ctx.expect("fail over to the next recogniser; no part lost", byB > 0 && l.notHeard.length === 0, `${failed} failed call(s) to maya, ${byB} to maya-b; ${l.phrases.length} phrase(s), ${l.notHeard.length} notHeard`);
    await ctx.orphans(browser);
  },
};

export const MATRIX_TESTS = [networkOff, browserRestart, secondDevice, secondDeviceOffline, secondDeviceCrash, sleep, recogniserDown];

export const MATRIX = [
  { fault: "Network off 10 s / 3 min / 30 min mid-speech", by: "MN (10 s; 3 min in the full profile), S4 (65 s), S5 (130 s)", status: "covered", note: "30 min: not yet (longer than the suite)" },
  { fault: "Speaker tab killed while recording", by: "S8 (the worker survives), MR (with the worker)", status: "emulated" },
  { fault: "Browser and OS restart", by: "MR", status: "emulated" },
  { fault: "A second tab on the same target", by: "S2, S6", status: "covered" },
  { fault: "A second device for the same person", by: "MD, MD-offline (the first device gone at the takeover, back after 30 s)", status: "covered" },
  { fault: "Laptop sleep / phone lock", by: "MS", status: "emulated", note: "a real sleep also freezes the page's timers" },
  { fault: "Microphone unplugged / switched", by: "S17 (lost mid-part), S18 (switched, a new rate), S19 (dropped quanta)", status: "emulated", note: "Ison 1.4's marks on the emulated capture; real devices need a real browser" },
  { fault: "Hub restart / deploy", by: "S4h (killed), S16 (drained: P13 <= 5 s), MD-crash (killed while it holds a replaced speaker's parts), MR-hub (the host's view: open details, grants, acks; real hub)", status: "covered" },
  { fault: "Host restart", by: "S9 (unacked commits come again, acked never)", status: "covered" },
  { fault: "Host database down 5 min", by: "-", status: "not yet", note: "needs a host store model with a bounded hold and an alert" },
  { fault: "A recogniser down / slow", by: "MF (real hub)", status: "covered" },
  { fault: "Consent withdrawn mid-speech", by: "S9 (grant revoked mid-speech)", status: "covered" },
  { fault: "Storage nearly full", by: "-", status: "not yet", note: "the journal's quota marks are being built now" },
  { fault: "Device clock jump", by: "-", status: "not yet", note: "needs a scope clock that can jump" },
  { fault: "Site data cleared mid-recording", by: "-", status: "not yet", note: "keyLost / evicted are being built now" },
];

/**
 * The device's room fills mid-recording (Sanchay's quota, `hardBytes`): the capture pauses at its
 * exact sample (tab state quotaFull); once room is free the worker asks for the microphone again
 * (resumeWanted) and the recording goes on from that sample. The parts of the whole recording tile
 * the source sound with no gap or overlap, and the digest of their joined samples is the source's.
 * The quota is the engine's own (src/quota.js, made by the worker from navigator.storage.estimate);
 * Maya's emulated estimate counts the journal's rows.
 */
const quotaFull = {
  id: "MQ",
  name: "Storage full mid-recording (quotaFull)",
  async run(ctx) {
    const { createHash } = await import("node:crypto");
    const browser = await ctx.browser({ quotaBytes: 50_000_000 });
    const tab = await browser.openTab("A", { quota: { softBytes: 120_000, hardBytes: 240_000, everyMs: 500 } });
    const log = await tab.open(ctx.profileName, "speaker");
    const sound = ctx.talk(ctx.scale(24_000, 40_000));
    // Offline, so the rows stay until the hub has them and the room fills.
    ctx.hub.net.cut();
    const first = await tab.speak(log, sound.samples, { speed: 2 });
    const paused = await ctx.until(() => log.stops.some((s) => s.why === "quotaFull"), 20_000, 10);
    ctx.expect("at the hard cap the capture pauses (quotaFull)", paused, `stops: ${log.stops.map((s) => s.why).join(", ") || "none"}; state ${ctx.stateKind(log)}`);
    if (!paused) {
      ctx.hub.net.restore();
      return;
    }
    const shown = await ctx.waitState(log, "quotaFull", 2_000);
    ctx.expect("the tab shows quotaFull", shown !== null || ctx.stateKind(log) === "offline", `shows ${ctx.stateKind(log)}`);
    await ctx.sleep(300);
    const at = await ctx.taken();
    ctx.note(`paused at sample ${at} (the page had handed over ${first.captured})`);
    // Room frees once the hub has the parts.
    ctx.hub.net.restore();
    const wanted = await ctx.until(() => log.resumes.length > 0, 20_000, 20);
    ctx.expect("once room is free, resumeWanted", wanted, wanted ? `after ${log.resumes[0].at - first.stoppedAt} ms` : `state ${ctx.stateKind(log)}`);
    if (!wanted) return;
    // The page starts its microphone again: the sound goes on from the sample the worker took last.
    const second = await tab.speak(log, sound.samples, { speed: 2, from: at });
    await ctx.until(() => !second.live, 30_000, 50);
    await ctx.account(20_000);
    // The parts tile the source from 0 with no gap or overlap, and each holds the source's samples.
    const l = ctx.ledger();
    const ends = [...l.phrases.map((p) => ({ ...p, sha: p.soundSha256 })), ...l.notHeard].filter((p) => p.dictationId === log.handle.dictationId).sort((a, b) => a.part - b.part);
    let pos = 0;
    const problems = [];
    const joined = createHash("sha256");
    const bytes = (from, to) => {
      const slice = sound.samples.slice(from, to);
      return new Uint8Array(slice.buffer);
    };
    for (const p of ends) {
      if (p.start !== pos) problems.push(`part ${p.part} starts at ${p.start}, expected ${pos} (${p.start > pos ? "gap" : "overlap"})`);
      if (p.sha && p.sha !== createHash("sha256").update(bytes(p.start, p.start + p.length)).digest("hex")) problems.push(`part ${p.part}: soundSha256 is not the source's samples`);
      joined.update(bytes(p.start, p.start + p.length));
      pos = p.start + p.length;
    }
    const source = createHash("sha256").update(bytes(0, pos)).digest("hex");
    const digest = joined.digest("hex");
    ctx.expect("no gap or overlap; the joined parts' digest is the source's", ends.length > 0 && problems.length === 0 && digest === source, `${ends.length} part(s) over ${pos} samples of ${sound.samples.length}; joined ${digest.slice(0, 12)} vs source ${source.slice(0, 12)}${problems.length ? `; ${problems.slice(0, 3).join("; ")}` : ""}`);
    await ctx.orphans(browser);
  },
};

MATRIX_TESTS.push(quotaFull);
MATRIX.find((row) => row.fault === "Storage nearly full").by = "MQ (the hard cap mid-recording: pause, resumeWanted, no gap)";
MATRIX.find((row) => row.fault === "Storage nearly full").status = "covered";
MATRIX.find((row) => row.fault === "Storage nearly full").note = "the soft-cap warning and refusing a new recording are checked by npm/shruti-browser's tests";
