// S15 Key terms and quiet speech: a profile word list of 10 terms; speech at -20 dB (about -40
// dBFS RMS) with gain control off; then pure silence. The hub's default hearUnvoiced "ask": a
// part the client heard no voice in is still heard, with no word list, and its empty answer ends
// it as notHeard "unvoiced" (no phrase).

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
    const phrasesBefore = ctx.ledger().phrases.length;
    const notHeardBefore = ctx.ledger().notHeard.length;
    const withList = quietCalls.filter((c) => TERMS.every((t) => c.wordList.includes(t)));
    ctx.expect("quiet speech reaches a recogniser", quietCalls.length > 0, `${quietCalls.length} call(s) for ${ctx.ledger().cuts.size} part(s)`);
    ctx.expect("quiet speech gets the word list", quietCalls.length > 0 && withList.length === quietCalls.length, `${withList.length} of ${quietCalls.length} call(s) carried all 10 terms`);
    const silence = new Int16Array(16_000 * 6);
    const two = await tab.speak(log, silence, { speed: 2 });
    await ctx.until(() => !two.live, 20_000, 50);
    await ctx.account();
    const l = ctx.ledger();
    const later = ctx.hearing.calls.slice(quietCalls.length);
    const silent = ctx.hearing.calls.filter((c) => c.level < SILENCE_MEAN);
    const listed = silent.filter((c) => c.wordList.length > 0);
    const invented = l.phrases.slice(phrasesBefore).filter((p) => p.text !== "");
    const unvoiced = l.notHeard.slice(notHeardBefore).filter((n) => n.reason === "unvoiced");
    ctx.expect("silence gets no word list and no words", listed.length === 0 && invented.length === 0, `${listed.length} of ${silent.length} call(s) of silence carried a word list (${later.length} call(s) after the silence began); ${invented.length} phrase(s) with words`);
    ctx.expect("silence ends as notHeard unvoiced, no phrase", l.phrases.length === phrasesBefore && unvoiced.length > 0, `${l.phrases.length - phrasesBefore} phrase(s) and ${unvoiced.length} notHeard "unvoiced" after the silence began`);
    await ctx.orphans(browser);
  },
};
