// S8 Speaker tab crash: the speaker tab's renderer crashes (then, on another dictation, freezes
// with its locks held); a viewer tab must show speakerGone within 0.5 s either way. Emulated: a
// crash kills the tab's scope (its Web Locks let go at once, its timers, port and capture stop,
// no goodbye); a freeze stops everything of the page and keeps its locks, as a renderer that hangs
// or a crash through DevTools (Page.crash) that is slow to let them go: the worker must see the
// capture's frames stop, not wait for the lock or its 3 s heartbeat. Last, a live tab's capture
// stalls 400 ms and goes on: the dictation pauses, then resumes by itself with nothing lost.

export default {
  id: "S8",
  name: "Speaker tab crash",
  async run(ctx) {
    ctx.emulated("renderer crash: the tab's scope killed (locks dropped, timers, ports and capture stopped)");
    ctx.emulated("renderer hang or a crash through DevTools: the tab's scope frozen (locks kept, frames stop)");
    ctx.emulated("a stalled capture worker: no frames for 400 ms, then on (the time stalled is not sound)");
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
    // Frozen with its locks held, on a second dictation.
    const c = await browser.openTab("C");
    const w = await browser.openTab("W");
    const logC = await c.open(ctx.profileName, "speaker");
    const logW = await w.attach(logC.handle.dictationId, "viewer");
    const sound2 = ctx.talk(ctx.scale(12_000, 20_000));
    await c.speak(logC, sound2.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_000, 4_000));
    c.hang();
    const hang = await ctx.waitState(logW, "speakerGone", 8_000);
    ctx.expect("frozen with its locks held: the viewer shows speakerGone within 0.5 s", hang !== null && hang <= 500, hang === null ? `viewer shows ${ctx.stateKind(logW)}` : `${hang} ms`);
    // A live tab whose capture worker stalls 400 ms (a pause in that worker, a starved phone):
    // the soft gone pauses the dictation, the frames coming back resume it by themselves.
    const e = await browser.openTab("E");
    const g = await browser.openTab("G");
    const logE = await e.open(ctx.profileName, "speaker");
    await g.attach(logE.handle.dictationId, "viewer");
    const sound3 = ctx.talk(ctx.scale(12_000, 20_000));
    const capture3 = await e.speak(logE, sound3.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(2_000, 4_000));
    const stalledAt = Date.now();
    capture3.suspend(400);
    await ctx.sleep(600);
    const back = await ctx.waitState(logE, "speaking", 2_000);
    const wentGone = logE.states.some((s) => s.at >= stalledAt && s.state?.kind === "speakerGone");
    ctx.expect("a 400 ms stall: paused, then speaking again by itself", back !== null && wentGone && capture3.live, `states since the stall: ${logE.states.filter((s) => s.at >= stalledAt).map((s) => s.state?.kind).join(", ")}; capture live: ${capture3.live}`);
    ctx.expect("a 400 ms stall: the capture is never told to stop", logE.stops.length === 0, logE.stops.map((s) => s.why).join(", "));
    await ctx.sleep(1_000);
    capture3.stop();
    await ctx.account();
    await ctx.orphans(browser);
  },
};
