// S4h Hub down: the hub process is killed for 60 s (fast profile: 6 s ± 1), then restarted.
// The fault matrix's "hub restart / deploy" row: resume within 5 s from the journals.

export default {
  id: "S4h",
  name: "Hub down 60 s",
  async run(ctx) {
    const downMs = ctx.scale(ctx.rand.jitter(6_000, 1_000), ctx.rand.jitter(60_000, 3_000));
    const beforeMs = ctx.rand.int(4_000, 7_000);
    const afterMs = ctx.scale(6_000, 10_000);
    const sound = ctx.talk(beforeMs + downMs + afterMs);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);
    // The first part the hub had not ended when it died.
    const before = ctx.ledger();
    const ended = new Set([...before.phrases, ...before.notHeard].map((p) => p.part));
    for (const place of before.voiceless.keys()) ended.add(Number(place.split("/").pop()));
    let firstOpen = 0;
    while (ended.has(firstOpen)) firstOpen += 1;
    const killedAt = Date.now();
    await ctx.hub.kill();
    ctx.note(`hub killed at ${beforeMs} ms for ${downMs} ms; first part not ended ${firstOpen}`);
    await ctx.sleep(downMs);
    const restartAt = Date.now();
    await ctx.hub.restart();
    const resumed = await ctx.waitState(log, "speaking", 15_000);
    const resumeMs = resumed === null ? null : Date.now() - restartAt;
    ctx.expect("resume <= 5 s after the hub restarts (from the journals)", resumeMs !== null && resumeMs <= 5_000, resumeMs === null ? `not resumed (shows ${ctx.stateKind(log)})` : `${resumeMs} ms`);
    ctx.expect("the capture survives", capture.live || capture.why === "ended", `capture ${capture.live ? "live" : capture.why}`);
    ctx.expect("no micFailed", !log.states.some((s) => s.state?.kind === "micFailed"), "never shown");
    // The first sound sent after the restart is from the first part the hub had not ended.
    await ctx.until(() => ctx.observed.some((o) => o.kind === "sound" && o.sentAt > restartAt), 10_000, 20);
    const first = ctx.observed.filter((o) => o.kind === "sound" && o.sentAt > restartAt).sort((a, b) => a.sentAt - b.sentAt)[0];
    ctx.expect("resend from the first unconfirmed part", first && first.part <= firstOpen, first ? `first resend: part ${first.part} offset ${first.offset} (first not ended at the kill: ${firstOpen})` : "nothing sent after the restart");
    ctx.note(`killed ${killedAt - capture.startedAt} ms into the capture`);
    await ctx.finish(tab, log, capture);
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};
