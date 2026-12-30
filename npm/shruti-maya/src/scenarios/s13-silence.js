// S13 Silence: a second of digital silence mid-speech, then a 10 s recording of pure silence.
// Run with the hub's hearUnvoiced "skip": a part the client heard no voice in reaches no
// recogniser and ends as notHeard "unvoiced" (S15 covers the default, "ask").

import { SILENCE_MEAN } from "../recogniser.js";

export default {
  id: "S13",
  name: "Silence",
  hubOptions: () => ({ hearUnvoiced: "skip" }),
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const speech = ctx.speech([{ kind: "pause", ms: 300 }, { kind: "speech", ms: ctx.rand.int(3_000, 5_000) }, { kind: "silence", ms: 1_000 }, { kind: "speech", ms: ctx.rand.int(3_000, 5_000) }, { kind: "pause", ms: 1_200 }]);
    const one = await tab.speak(log, speech.samples, { speed: 1 });
    await ctx.finish(tab, log, one);
    await ctx.settle(null, 10_000);
    const phrasesBefore = ctx.ledger().phrases.length;
    const notHeardBefore = ctx.ledger().notHeard.length;
    const callsBefore = ctx.hearing.calls.length;
    const silence = new Int16Array(16_000 * 10);
    const two = await tab.speak(log, silence, { speed: 2 });
    await ctx.until(() => !two.live, 20_000, 50);
    await ctx.account();
    const l = ctx.ledger();
    const fromSilence = l.phrases.slice(phrasesBefore);
    const words = fromSilence.filter((p) => p.text !== "");
    const quietCalls = ctx.hearing.calls.filter((c) => c.level < SILENCE_MEAN);
    const unvoiced = l.notHeard.slice(notHeardBefore).filter((n) => n.reason === "unvoiced");
    ctx.expect("silence ends as notHeard unvoiced, no phrase", fromSilence.length === 0 && unvoiced.length > 0, `${fromSilence.length} phrase(s) and ${unvoiced.length} notHeard "unvoiced" for 10 s of silence`);
    ctx.expect("no phrase invented from silence", words.length === 0, `${words.length} phrase(s) with words for 10 s of silence (${fromSilence.length} phrase(s) in all, ${ctx.hearing.calls.length - callsBefore} recogniser call(s))`);
    ctx.expect("silence never reaches a recogniser", quietCalls.length === 0, `${quietCalls.length} call(s) of silence out of ${ctx.hearing.calls.length}`);
    await ctx.orphans(browser);
  },
};
