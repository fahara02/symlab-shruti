// S5 Long outage with re-home: the dictation expires while the device is offline (expiry 120 s,
// offline 130 s; fast profile: expiry 5 s, offline 6 to 7 s), then the network returns. Ten runs:
// five with lookBackMs 0, five with 300; then two more under voicedRule "share" (a part judged
// silent is discarded on the device), where the part sequence must stay continuous and the
// discarded ranges must close the timeline.

import { placeOf } from "../checks.js";
import { DICTATION } from "../run.js";

export default {
  id: "S5",
  name: "Long outage with re-home",
  runs: () => 12,
  cutting: (ctx) => ({ ...DICTATION, lookBackMs: ctx.run < 5 || ctx.run === 10 ? 0 : 300, ...(ctx.run >= 10 ? { voicedRule: "share" } : {}) }),
  hubOptions: (ctx) => ({ expirySeconds: ctx.scale(5, 120) }),
  async run(ctx) {
    const outageMs = ctx.scale(6_000 + ctx.rand.int(0, 1_000), ctx.rand.jitter(130_000, 3_000));
    const beforeMs = ctx.rand.int(2_000, 3_500);
    const afterMs = ctx.scale(3_000, 8_000);
    const share = ctx.cutting.voicedRule === "share";
    ctx.note(`lookBackMs ${ctx.cutting.lookBackMs}${share ? ', voicedRule "share"' : ""}; offline ${outageMs} ms after ${beforeMs} ms`);
    // Under "share", long room-only stretches, so parts are judged silent and discarded.
    const sound = ctx.talk(beforeMs + outageMs + afterMs + 8_000, share ? { longPause: 0.5 } : undefined);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const first = log.handle.dictationId;
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);
    ctx.hub.net.cut();
    await ctx.sleep(outageMs);
    ctx.hub.net.restore();
    // The host is asked for the dictation in its place (onGone), then the tab's handle moves to it.
    const moved = await ctx.until(() => tab.notes.some((n) => n.kind === "gone") && log.handle.dictationId !== first, 30_000, 20);
    ctx.expect("re-home to a new dictation", moved && log.handle.dictationId !== first, moved ? `${first} -> ${log.handle.dictationId}` : `no re-home (shows ${ctx.stateKind(log)})`);
    await ctx.sleep(afterMs);
    await ctx.stopSpeaking(tab, log);
    await ctx.account(25_000);
    // Every part cut in the first dictation that did not end there ends in the new one, once,
    // naming where it was first cut.
    const l = ctx.ledger();
    const endedIn = new Set();
    for (const p of [...l.phrases, ...l.notHeard]) endedIn.add(`${p.dictationId}/${p.part}`);
    for (const place of l.voiceless.keys()) endedIn.add(place);
    const unfinished = [...l.cuts.values()].filter((c) => c.dictationId === first && !endedIn.has(`${first}/${c.part}`)).map((c) => `${first}/${c.part}`);
    const arrived = new Set();
    for (const p of l.phrases) if (p.rehomedFrom) arrived.add(placeOf(p.dictationId, p.part, p.rehomedFrom));
    for (const c of l.cuts.values()) if (c.rehomedFrom && endedIn.has(`${c.dictationId}/${c.part}`)) arrived.add(placeOf(c.dictationId, c.part, c.rehomedFrom));
    for (const place of l.voiceless.keys()) arrived.add(place);
    const lost = unfinished.filter((place) => !arrived.has(place));
    const wrong = l.phrases.filter((p) => p.rehomedFrom && p.rehomedFrom.dictationId !== first).map((p) => `${p.dictationId}/${p.part}->${p.rehomedFrom.dictationId}`);
    const movedCount = l.phrases.filter((p) => p.rehomedFrom).length;
    ctx.expect("rehomedFrom set on moved parts", moved && lost.length === 0 && wrong.length === 0, `${movedCount} moved phrase(s) name the first dictation; ${unfinished.length} part(s) unfinished there${lost.length ? `; not arrived: ${lost.join(", ")}` : ""}${wrong.length ? `; wrong origin: ${wrong.join(", ")}` : ""}`);
    if (share) shareChecks(ctx, l, capture);
    await ctx.orphans(browser);
  },
};

/**
 * Under voicedRule "share": every part number of each dictation ends (phrase, notHeard,
 * discarded, missing, or quietly without a voice), with no hole; and, when the discard command and
 * the discarded event carry their range (`partStart`, `length`), the ranges of the whole chain tile
 * the timeline from 0 and add up to every sample captured.
 */
function shareChecks(ctx, l, capture) {
  const parts = new Map();
  const add = (id, part, range) => {
    const list = parts.get(id) ?? new Map();
    list.set(part, range);
    parts.set(id, list);
  };
  for (const p of l.phrases) add(p.dictationId, p.part, { start: p.start, length: p.length, from: p.rehomedFrom });
  for (const n of l.notHeard) add(n.dictationId, n.part, { start: n.start, length: n.length });
  for (const d of l.discarded) add(d.dictationId, d.part, Number.isSafeInteger(d.length) ? { start: d.partStart, length: d.length, discarded: true } : { discarded: true });
  for (const m of l.missing) for (let p = m.part; p <= m.last; p++) add(m.dictationId, p, { missing: true });
  for (const c of l.cuts.values()) if (c.voiced === false && !parts.get(c.dictationId)?.has(c.part)) add(c.dictationId, c.part, { start: c.partStart, length: c.length });
  const holes = [];
  for (const [id, list] of parts) {
    const max = Math.max(...list.keys());
    for (let p = 0; p <= max; p++) if (!list.has(p)) holes.push(`${id}/${p}`);
  }
  ctx.expect('voicedRule "share": the part sequence is continuous', holes.length === 0, holes.length ? `no end for ${holes.slice(0, 6).join(", ")}` : `${[...parts.values()].reduce((a, m) => a + m.size, 0)} part(s), ${l.discarded.length} discarded`);
  const ranged = l.discarded.length === 0 || l.discarded.every((d) => Number.isSafeInteger(d.partStart) && Number.isSafeInteger(d.length));
  if (!ranged) {
    ctx.skip('voicedRule "share": phrases + notHeard + discarded ranges cover every sample, offsets right', "needs discard ranges (partStart, length on the discard command and the discarded event)");
    return;
  }
  // The newest dictation holds the moved parts and the new ones: its ranges tile from 0; the
  // first dictation's ended parts tile from 0 up to where the moved ones begin.
  let total = 0;
  const bad = [];
  for (const [id, list] of parts) {
    const ranges = [...list.entries()].sort((a, b) => a[0] - b[0]).map(([, r]) => r).filter((r) => !r.missing);
    let at = ranges[0]?.start ?? 0;
    for (const r of ranges) {
      if (r.start !== at) bad.push(`${id}: a part starts at ${r.start}, expected ${at}`);
      at = r.start + r.length;
      total += r.length;
    }
  }
  const missing = l.missing.length;
  ctx.expect('voicedRule "share": phrases + notHeard + discarded ranges cover every sample, offsets right', bad.length === 0 && missing === 0 && Math.abs(capture.captured - total) <= 4_000 + 4 * 320, `${total} of ${capture.captured} sample(s) in ranges${bad.length ? `; ${bad.slice(0, 3).join("; ")}` : ""}${missing ? `; ${missing} missing` : ""}`);
}
