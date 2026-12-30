// S5 Long outage with re-home: the dictation expires while the device is offline (expiry 120 s,
// offline 130 s; fast profile: expiry 5 s, offline 6 to 7 s), then the network returns. Ten runs:
// five with lookBackMs 0, five with 300.

import { placeOf } from "../checks.js";
import { DICTATION } from "../run.js";

export default {
  id: "S5",
  name: "Long outage with re-home",
  runs: () => 10,
  cutting: (ctx) => ({ ...DICTATION, lookBackMs: ctx.run < 5 ? 0 : 300 }),
  hubOptions: (ctx) => ({ expirySeconds: ctx.scale(5, 120) }),
  async run(ctx) {
    const outageMs = ctx.scale(6_000 + ctx.rand.int(0, 1_000), ctx.rand.jitter(130_000, 3_000));
    const beforeMs = ctx.rand.int(2_000, 3_500);
    const afterMs = ctx.scale(3_000, 8_000);
    ctx.note(`lookBackMs ${ctx.cutting.lookBackMs}; offline ${outageMs} ms after ${beforeMs} ms`);
    const sound = ctx.talk(beforeMs + outageMs + afterMs + 8_000);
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
    await ctx.orphans(browser);
  },
};
