// S12 Second speak() in one tab: the old capture stops and lets its microphone go; the new speaks.

export default {
  id: "S12",
  name: "Second speak() in one tab",
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const first = ctx.talk(ctx.scale(10_000, 15_000));
    const second = ctx.talk(ctx.scale(8_000, 15_000));
    const old = await tab.speak(log, first.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_500, 4_500));
    const began = Date.now();
    const fresh = await tab.speak(log, second.samples, { speed: 1 });
    await ctx.until(() => old.stoppedAt !== null, 2_000, 2);
    ctx.stops.push({ what: "a second speak() stops the first capture", ms: ctx.stopTook(old, began) });
    ctx.expect("the old capture stops and releases its microphone", old.stoppedAt !== null && !old.live, old.stoppedAt ? `after ${old.stoppedAt - began} ms` : "still capturing");
    await ctx.sleep(1_500);
    const speaking = ctx.stateKind(log) === "speaking";
    const before = fresh.captured;
    await ctx.sleep(1_000);
    ctx.expect("the new capture keeps speaking", speaking && fresh.live && fresh.captured > before, `state ${ctx.stateKind(log)}, new capture ${fresh.live ? "live" : fresh.why}`);
    await ctx.finish(tab, log, fresh);
    await ctx.account();
    await ctx.orphans(browser);
  },
};
