// S4 Network cut: the network goes for 65 s mid-speech (fast profile: 8 s ± 1), then comes back.

export default {
  id: "S4",
  name: "Network cut 65 s",
  async run(ctx) {
    const cutMs = ctx.scale(ctx.rand.jitter(8_000, 1_000), ctx.rand.jitter(65_000, 3_000));
    const beforeMs = ctx.rand.int(4_000, 7_000);
    const afterMs = ctx.scale(6_000, 10_000);
    const sound = ctx.talk(beforeMs + cutMs + afterMs);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);
    const cutAt = Date.now();
    ctx.hub.net.cut();
    ctx.note(`network cut at ${beforeMs} ms for ${cutMs} ms`);
    const offline = await ctx.waitState(log, "offline", 5_000);
    ctx.expect("the speaker shows offline", offline !== null, `shows ${ctx.stateKind(log)}`);
    await ctx.sleep(Math.max(0, cutMs - (Date.now() - cutAt) - 300));
    // Kept parts while offline: what the tab says against the parts the device keeps.
    const shown = log.handle.state();
    const keptParts = new Set(browser.rows().filter((r) => r.dictationId === log.handle.dictationId && r.kind === "cut").map((r) => r.part));
    ctx.expect("the kept-parts count is correct while offline", shown?.kind === "offline" && shown.keptParts === keptParts.size, `tab says ${shown?.kind} keptParts=${shown?.keptParts}; the journal keeps ${keptParts.size} cut part(s)`);
    await ctx.sleep(Math.max(0, cutMs - (Date.now() - cutAt)));
    const restoredAt = Date.now();
    ctx.hub.net.restore();
    const resumed = await ctx.waitState(log, "speaking", 15_000);
    ctx.expect("resumed <= 2 s after the restore", resumed !== null && resumed <= 2_000, resumed === null ? "not resumed within 15 s" : `${resumed} ms`);
    // Catch-up: the sound kept while offline reaches the hub at 4x real time or faster.
    const backlogEnd = Math.floor(((restoredAt - capture.startedAt) * 16_000) / 1000);
    const caught = await ctx.until(() => {
      const l = ctx.ledger();
      const done = l.phrases.concat(l.notHeard).map((p) => p.start + p.length);
      return done.some((end) => end >= backlogEnd - 16_000 * 2);
    }, 30_000, 20);
    const catchMs = Date.now() - restoredAt - (resumed ?? 0);
    const ratio = (cutMs / Math.max(1, catchMs)).toFixed(1);
    ctx.expect("catch-up >= 4x real time", caught && cutMs / Math.max(1, catchMs) >= 4, caught ? `${cutMs} ms of sound in ${catchMs} ms after resuming (${ratio}x)` : "the backlog never arrived");
    await ctx.finish(tab, log, capture);
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};
