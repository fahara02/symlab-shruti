// S19 Dropped render quanta (Ison 1.4's gap): one to three quanta of a 48 kHz context never
// reached the worklet, so their samples (43, 85 or 128 at 16 kHz) are missing before the mark.
// The open part is cut there, one part number is left for the lost samples and never sent, and
// the next part starts after them: the hub reports exactly that part missing, up to where the
// next part starts (reported loss, P6). Red on a silent splice (no missing, the next part at the
// mark) and on silent padding (the lost samples sent as anything).

import { markChecks, speakWithMark } from "./ison-marks.js";

export default {
  id: "S19",
  name: "Dropped render quanta",
  async run(ctx) {
    const quanta = ctx.rand.int(1, 3);
    const lost = Math.round((quanta * 128 * 16_000) / 48_000);
    const { browser, log, at } = await speakWithMark(ctx, { type: "gap", samples: lost, why: "dropped" }, { lost });
    await markChecks(ctx, { log, at, lost, segment: { after: "gap", why: "dropped", samples: lost } });
    await ctx.orphans(browser);
  },
};
