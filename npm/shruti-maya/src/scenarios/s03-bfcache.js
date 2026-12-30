// S3 Back/forward cache: the speaker tab is hidden (page hide) and shown again (page show,
// persisted). Emulated: Maya dispatches the page's pagehide and pageshow events; a real browser
// also freezes the page while it is in the cache (and may not keep a page with a live
// microphone in it at all).

export default {
  id: "S3",
  name: "Back/forward cache",
  async run(ctx) {
    ctx.emulated("bfcache: pagehide/pageshow(persisted) dispatched in node, the capture suspended in between; the page's own timers are not frozen");
    const browser = await ctx.browser();
    const a = await browser.openTab("A");
    const v = await browser.openTab("V");
    const sound = ctx.talk(ctx.scale(10_000, 20_000));
    const log = await a.open(ctx.profileName, "speaker");
    const logV = await v.attach(log.handle.dictationId, "viewer");
    const capture = await a.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_500, 4_000));
    const hiddenAt = Date.now();
    a.hide();
    // The worker lets the hidden speaker go: the viewer sees it go, and the page is told to stop
    // its capture (its microphone let go).
    const gone = await ctx.waitState(logV, ["speakerGone", "paused"], 4_000);
    ctx.expect("the viewer sees the hidden speaker go", gone !== null, `viewer shows ${ctx.stateKind(logV)}`);
    await ctx.until(() => capture.stoppedAt !== null, 2_000, 5);
    ctx.stops.push({ what: "page hide stops the capture", ms: ctx.stopTook(capture, hiddenAt) });
    await ctx.sleep(ctx.rand.int(500, 1_500));
    a.show();
    // It returns, and never takes the speaker back by itself.
    await ctx.sleep(2_000);
    const kind = ctx.stateKind(log);
    const after = log.states.filter((s) => s.at >= hiddenAt).map((s) => s.state?.kind);
    ctx.expect("it returns as a viewer, not speaking", kind !== "speaking" && kind !== "connecting", `A shows ${kind}`);
    ctx.expect("it never takes the speaker back by itself", !after.includes("speaking"), `states after hide: ${after.join(", ")}`);
    ctx.expect("the hidden page's capture is stopped (its microphone let go)", capture.stoppedAt !== null && !capture.live, capture.live ? `still capturing after the return (${capture.captured} samples handed over in all)` : `stopped (${capture.why})`);
    if (capture.live) capture.stop();
    await ctx.account();
    await ctx.orphans(browser);
  },
};
