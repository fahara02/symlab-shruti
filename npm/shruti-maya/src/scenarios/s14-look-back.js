// S14 Look-back cut: speech with long runs (hard cuts happen), lookBackMs 0 against 300.

import { midWord, RATE } from "../sound.js";
import { DICTATION } from "../run.js";
import { accounting } from "../checks.js";

export default {
  id: "S14",
  name: "Look-back cut",
  async run(ctx) {
    const plan = [{ kind: "pause", ms: 300 }];
    for (let i = 0; i < ctx.scale(3, 5); i++) plan.push({ kind: "speech", ms: ctx.rand.int(9_000, 13_000) }, { kind: "pause", ms: ctx.rand.int(1_100, 1_500) });
    const sound = ctx.speech(plan);
    const hardMax = (DICTATION.hardMaxMs * RATE) / 1000;
    const outcome = {};
    for (const lookBackMs of [0, 300]) {
      const browser = await ctx.browser();
      const tab = await browser.openTab(`L${lookBackMs}`, { cutting: { ...DICTATION, lookBackMs } });
      const log = await tab.open(ctx.profileName, "speaker");
      const capture = await tab.speak(log, sound.samples, { speed: 3 });
      await ctx.finish(tab, log, capture);
      await ctx.settle(null, 15_000);
      const l = ctx.ledger();
      const cuts = [...l.cuts.values()].filter((c) => c.dictationId === log.handle.dictationId).sort((a, b) => a.part - b.part);
      const lookBack = (lookBackMs * RATE) / 1000;
      const hard = cuts.slice(0, -1).filter((c) => c.length >= hardMax - lookBack - 320);
      const atHard = cuts.filter((c) => c.length === hardMax);
      const inside = midWord(hard.map((c) => c.partStart + c.length), sound.words);
      outcome[lookBackMs] = { cuts: cuts.length, hard: hard.length, atHard: atHard.length, midWord: inside.length };
      await ctx.orphans(browser, { label: ` (lookBackMs ${lookBackMs})` });
    }
    ctx.note(`lookBackMs 0: ${JSON.stringify(outcome[0])}; 300: ${JSON.stringify(outcome[300])}`);
    const o = outcome[300];
    ctx.expect("with 300: 0 hard cuts landing at hardMax", o.atHard === 0, `${o.atHard} of ${o.cuts} (with 0: ${outcome[0].atHard})`);
    ctx.expect("with 300: 0 mid-word hard cuts", o.hard > 0 && o.midWord === 0, `${o.midWord} of ${o.hard} hard cut(s) inside a word (with 0: ${outcome[0].midWord} of ${outcome[0].hard})`);
    ctx.skip("no measurable added live-word delay", "live words are off in Maya's profile: the scripted recogniser has no live pass");
    for (const c of accounting({ ledger: ctx.ledger(), taken: await ctx.taken(), captures: ctx.captures() })) ctx.check(c);
    ctx.accounted = true;
  },
};
