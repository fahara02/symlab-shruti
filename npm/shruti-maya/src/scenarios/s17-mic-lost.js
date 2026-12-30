// S17 Microphone lost mid-part (Ison 1.4's micLost): the open part is cut at the mark's sample,
// no frame comes for a second (the system took the audio), then the capture goes on as a new
// segment. Nothing captured in between, so nothing is lost: the next part starts at the very next
// sample and says why (`segment: { after: "micLost", why }`). Red on a silent splice (no cut at
// the mark) and on silent padding (samples the capture never gave).

import { markChecks, speakWithMark } from "./ison-marks.js";

export default {
  id: "S17",
  name: "Microphone lost mid-part",
  async run(ctx) {
    const why = ctx.rand.pick(["muted", "suspended", "interrupted"]);
    const { browser, log, at } = await speakWithMark(ctx, { type: "micLost", why }, { pauseMs: ctx.rand.int(600, 1_200) });
    const said = log.states.some(({ state }) => state?.kind === "speaking" && state.micLost === why);
    ctx.expect("the speaking state said the microphone was lost", said, `micLost ${why} at sample ${at}; states ${[...new Set(log.states.map(({ state }) => (state?.micLost ? `${state.kind}(${state.micLost})` : state?.kind)))].join(", ")}`);
    await markChecks(ctx, { log, at, segment: { after: "micLost", why } });
    await ctx.orphans(browser);
  },
};
