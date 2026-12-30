// S8 Speaker tab crash: the speaker tab's renderer crashes (then, on another dictation, hangs);
// a viewer tab must show speakerGone within 0.5 s (crash) or 5 s (hang). Emulated: a crash kills
// the tab's scope (its Web Locks let go at once, its timers, port and capture stop, no goodbye);
// a hang freezes it (nothing of the page runs, its locks stay held).

export default {
  id: "S8",
  name: "Speaker tab crash",
  async run(ctx) {
    ctx.emulated("renderer crash: the tab's scope killed (locks dropped, timers, ports and capture stopped)");
    ctx.emulated("renderer hang: the tab's scope frozen (locks kept, frames stop)");
    const browser = await ctx.browser();
    // Crash.
    const a = await browser.openTab("A");
    const v = await browser.openTab("V");
    const logA = await a.open(ctx.profileName, "speaker");
    const logV = await v.attach(logA.handle.dictationId, "viewer");
    const sound = ctx.talk(ctx.scale(12_000, 20_000));
    await a.speak(logA, sound.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_000, 4_000));
    a.crash();
    const crash = await ctx.waitState(logV, "speakerGone", 3_000);
    ctx.expect("crash: the viewer shows speakerGone within 0.5 s", crash !== null && crash <= 500, crash === null ? `viewer shows ${ctx.stateKind(logV)}` : `${crash} ms`);
    // Hang, on a second dictation.
    const c = await browser.openTab("C");
    const w = await browser.openTab("W");
    const logC = await c.open(ctx.profileName, "speaker");
    const logW = await w.attach(logC.handle.dictationId, "viewer");
    const sound2 = ctx.talk(ctx.scale(12_000, 20_000));
    await c.speak(logC, sound2.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_000, 4_000));
    c.hang();
    const hang = await ctx.waitState(logW, "speakerGone", 8_000);
    ctx.expect("hang: the viewer shows speakerGone within 5 s", hang !== null && hang <= 5_000, hang === null ? `viewer shows ${ctx.stateKind(logW)}` : `${hang} ms`);
    await ctx.account();
    await ctx.orphans(browser);
  },
};
