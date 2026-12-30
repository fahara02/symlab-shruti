// S15 Key terms and quiet speech: a profile word list of 10 terms; speech at -20 dB (about -40
// dBFS RMS) with gain control off; then pure silence.

import { NORMAL_RMS } from "../sound.js";
import { SILENCE_MEAN } from "../recogniser.js";

const TERMS = ["turbine", "flange", "gasket", "manifold", "impeller", "bearing", "coupling", "actuator", "solenoid", "bypass"];

export default {
  id: "S15",
  name: "Key terms and quiet speech",
  hubOptions: () => ({ words: TERMS }),
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const quiet = ctx.speech(ctx.phrases(ctx.scale(10_000, 20_000), { pauseMs: [1_100, 1_400] }), { level: NORMAL_RMS / 10 });
    const one = await tab.speak(log, quiet.samples, { speed: 2 });
    await ctx.finish(tab, log, one);
    await ctx.settle(null, 10_000);
    const quietCalls = ctx.hearing.calls.slice();
    const withList = quietCalls.filter((c) => TERMS.every((t) => c.wordList.includes(t)));
    ctx.expect("quiet speech reaches a recogniser", quietCalls.length > 0, `${quietCalls.length} call(s) for ${ctx.ledger().cuts.size} part(s)`);
    ctx.expect("quiet speech gets the word list", quietCalls.length > 0 && withList.length === quietCalls.length, `${withList.length} of ${quietCalls.length} call(s) carried all 10 terms`);
    const silence = new Int16Array(16_000 * 6);
    const two = await tab.speak(log, silence, { speed: 2 });
    await ctx.until(() => !two.live, 20_000, 50);
    await ctx.account();
    const later = ctx.hearing.calls.slice(quietCalls.length);
    const silent = ctx.hearing.calls.filter((c) => c.level < SILENCE_MEAN);
    ctx.expect("silence gets no word list and no words", later.length === 0 && silent.length === 0, `${later.length} call(s) after the silence began; ${silent.length} of silence`);
    await ctx.orphans(browser);
  },
};
