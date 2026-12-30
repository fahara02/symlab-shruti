// S1 Single speaker: one tab, speech with the dictation profile, no fault.

import { midWord } from "../sound.js";
import { DICTATION } from "../run.js";

export default {
  id: "S1",
  name: "Single speaker",
  covers: ["common"],
  async run(ctx) {
    const totalMs = ctx.scale(30_000, 60_000);
    // Dictation opens with a short phrase and a pause (as "Findings." does), then speaks on.
    const opening = [{ kind: "pause", ms: 400 }, { kind: "speech", ms: ctx.rand.int(1_500, 1_800) }, { kind: "pause", ms: ctx.rand.int(1_100, 1_300) }];
    const sound = ctx.speech([...opening, ...ctx.phrases(totalMs - 3_500, { longPause: 0.1 }).slice(1)]);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    // The person presses stop half a second before the end of the sound.
    await ctx.until(() => capture.emitted >= sound.samples.length - 8_000, totalMs + 10_000, 20);
    await ctx.stopSpeaking(tab, log);
    await ctx.settle([tab]);
    const l = ctx.ledger();
    // The first phrase within 3 s of the first word (by the page's audio clock).
    const firstWord = sound.words[0].start;
    const spokenAt = capture.frameTimes[Math.floor(firstWord / 320)];
    const first = l.phrases.slice().sort((a, b) => a.at - b.at)[0];
    ctx.expect("first phrase <= 3 s after speech starts", first && first.at - spokenAt <= 3_000, first ? `${first.at - spokenAt} ms` : "no phrase");
    // Cuts: none at exactly hardMax; mid-word cuts at most 5 % of parts.
    const cuts = [...l.cuts.values()].filter((c) => c.dictationId === log.handle.dictationId).sort((a, b) => a.part - b.part);
    const hardMax = (DICTATION.hardMaxMs * 16_000) / 1000;
    const atHard = cuts.filter((c) => c.length === hardMax);
    ctx.expect("0 cuts at exactly hardMax", atHard.length === 0, `${atHard.length} of ${cuts.length}`);
    const boundaries = cuts.slice(0, -1).map((c) => c.partStart + c.length);
    const inside = midWord(boundaries, sound.words);
    ctx.expect("mid-word cuts <= 5 % of parts", inside.length <= 0.05 * cuts.length, `${inside.length} of ${cuts.length} parts`);
    // The journal empty within 50 ms of synced().
    await log.handle.synced();
    const syncedAt = Date.now();
    await ctx.until(() => browser.rows().length === 0, 50, 5);
    const left = browser.rows().length;
    ctx.expect("journal empty <= 50 ms after synced()", left === 0, left === 0 ? `empty ${Date.now() - syncedAt} ms after` : `${left} row(s) 50 ms after`);
    await ctx.orphans(browser);
  },
};
