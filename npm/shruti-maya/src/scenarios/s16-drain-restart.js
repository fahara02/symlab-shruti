// S16 Drain and restart: the hub drains before a restart (on the real hub the admin's call or
// SIGTERM, by the seed; on the fake hub its model of a drain), ends with 0 and starts again on its
// journal. P13, from the drain's start to the first sound the restarted hub takes, must be within
// 5 s (the fault matrix's "hub restart / deploy" row), with zero loss and no duplicates.

export default {
  id: "S16",
  name: "Drain and restart",
  hubOptions: () => ({ admin: true }),
  async run(ctx) {
    const beforeMs = ctx.rand.int(4_000, 7_000);
    const afterMs = ctx.scale(8_000, 12_000);
    const via = ctx.rand.chance(0.5) ? "admin" : "sigterm";
    const sound = ctx.talk(beforeMs + afterMs);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);

    const drainAt = Date.now();
    const ended = await ctx.hub.drain({ via });
    const exitAt = Date.now();
    const how = ctx.hubKind === "real" ? via : "fake";
    ctx.expect("the drained hub ends with 0", ended.code === 0, `exit ${ended.code} ${ended.signal ?? ""} ${exitAt - drainAt} ms after the drain (${how})`);
    await ctx.hub.restart();
    const restartAt = Date.now();

    // P13: drain -> ready -> the first resumed frame the restarted hub took.
    const resumed = () => ctx.observed.filter((o) => o.kind === "sound" && o.sentAt >= exitAt && o.answer?.kind === "taken").sort((a, b) => a.at - b.at)[0];
    await ctx.until(() => resumed() !== undefined, 10_000, 10);
    const first = resumed();
    const p13 = first ? first.at - drainAt : null;
    ctx.expect("P13: drain to the first resumed frame <= 5 s", p13 !== null && p13 <= 5_000, p13 === null ? `no frame taken after the restart (shows ${ctx.stateKind(log)})` : `${p13} ms (drain ${exitAt - drainAt} ms, start ${restartAt - exitAt} ms, first frame ${first.at - restartAt} ms after)`);
    ctx.expect("the capture survives", capture.live || capture.why === "ended", `capture ${capture.live ? "live" : capture.why}`);
    ctx.expect("no micFailed", !log.states.some((s) => s.state?.kind === "micFailed"), "never shown");
    await ctx.finish(tab, log, capture);
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};
