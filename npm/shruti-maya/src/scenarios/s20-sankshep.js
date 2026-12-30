// S20 Sankshep through a reconnect and a re-home: the hub takes Sankshep parts (its welcome says
// so) and the browser sends every part as Sankshep (the policy forced to "opus"; Ison's encoder
// is the fake codec). The network drops for a moment mid-speech and comes back (a reconnect),
// then goes for longer than the dictation's expiry (a re-home to a new dictation), then comes
// back. Nothing is lost: every sample taken reaches the hub once, and parts went as Sankshep.

export default {
  id: "S20",
  name: "Sankshep parts survive a reconnect and a re-home",
  sankshep: () => ({ force: "opus" }),
  hubOptions: (ctx) => ({ sankshep: true, expirySeconds: ctx.scale(5, 120) }),
  async run(ctx) {
    const beforeMs = ctx.rand.int(2_500, 3_500);
    const blipMs = ctx.rand.int(800, 1_500);
    const middleMs = ctx.scale(3_000, 6_000);
    const outageMs = ctx.scale(6_000 + ctx.rand.int(0, 1_000), ctx.rand.jitter(130_000, 3_000));
    const afterMs = ctx.scale(3_000, 8_000);
    ctx.note(`a ${blipMs} ms drop after ${beforeMs} ms; then offline ${outageMs} ms`);
    const sound = ctx.talk(beforeMs + blipMs + middleMs + outageMs + afterMs + 8_000);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const first = log.handle.dictationId;
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);
    ctx.hub.net.cut();
    await ctx.sleep(blipMs);
    ctx.hub.net.restore();
    const resumed = await ctx.waitOnline(log, 15_000);
    ctx.expect("the link comes back after the drop", resumed !== null, resumed === null ? "not back within 15 s" : `${resumed} ms`);
    await ctx.sleep(middleMs);
    ctx.hub.net.cut();
    await ctx.sleep(outageMs);
    ctx.hub.net.restore();
    const moved = await ctx.until(() => tab.notes.some((n) => n.kind === "gone") && log.handle.dictationId !== first, 30_000, 20);
    ctx.expect("re-home to a new dictation", moved, moved ? `${first} -> ${log.handle.dictationId}` : `no re-home (shows ${ctx.stateKind(log)})`);
    await ctx.sleep(afterMs);
    await ctx.stopSpeaking(tab, log);
    await ctx.account(25_000);
    const coded = ctx.observed.filter((e) => e.kind === "command" && e.command?.kind === "sound" && e.command.codec === "opus");
    const taken = coded.filter((e) => e.answer?.kind === "taken" || e.answer?.kind === "alreadyHad");
    const refused = coded.filter((e) => e.answer?.kind === "refused");
    const places = new Set(taken.map((e) => `${e.dictationId}/${e.command.part}`));
    ctx.expect("parts went as Sankshep, and the hub took them", taken.length > 0 && refused.length === 0, `${taken.length} Sankshep sound(s) taken for ${places.size} part(s); ${refused.length} refused; Ison encoded ${capture.encoded}`);
    const intoNew = taken.some((e) => e.dictationId !== first);
    ctx.expect("Sankshep parts reached the new dictation after the re-home", !moved || intoNew, intoNew ? "yes" : "none after the re-home");
    await ctx.orphans(browser);
  },
};
