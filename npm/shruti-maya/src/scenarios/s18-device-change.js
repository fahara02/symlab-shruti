// S18 Device change with a new sample rate (Ison 1.4's deviceChange, the worklet resampling to
// 16 kHz): the open part is cut at the mark's sample and the next part says the new rate
// (`segment: { after: "deviceChange", sampleRate }`). The new device's processing comes with it;
// one the browser forced on shows in the speaking state and reaches the page, never hidden.

import { markChecks, speakWithMark } from "./ison-marks.js";

export default {
  id: "S18",
  name: "Device change with a new rate",
  async run(ctx) {
    const sampleRate = ctx.rand.pick([8_000, 44_100, 48_000]);
    const from = { deviceId: "built-in", groupId: "g1", label: "" };
    const to = { deviceId: "headset", groupId: "g2", label: "" };
    const processing = { type: "processing", echoCancellation: true, noiseSuppression: false, autoGainControl: false };
    const forced = { type: "processingForced", which: "echoCancellation" };
    const { browser, log, at } = await speakWithMark(ctx, { type: "deviceChange", from, to, sampleRate }, { after: [processing, forced] });
    const shown = log.states.some(({ state }) => state?.kind === "speaking" && state.processingForced?.includes("echoCancellation"));
    ctx.expect("forced processing shows in the speaking state", shown, `deviceChange to ${sampleRate} Hz at sample ${at}`);
    const heard = log.marks.map(({ mark }) => mark.type);
    ctx.expect("the page hears every mark, in order", heard.join() === "deviceChange,processing,processingForced", heard.join(", ") || "none");
    await markChecks(ctx, { log, at, segment: { after: "deviceChange", sampleRate } });
    await ctx.orphans(browser);
  },
};
