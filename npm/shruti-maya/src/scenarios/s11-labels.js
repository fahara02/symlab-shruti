// S11 Part labels and spoken time: label("x") mid-part, label(null) later; saidAtMs on every phrase.

export default {
  id: "S11",
  name: "Part labels and spoken time",
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const sound = ctx.speech([{ kind: "pause", ms: 300 }, { kind: "speech", ms: 4_000 }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: 5_000 }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: 3_000 }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: 3_500 }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: 3_000 }, { kind: "pause", ms: 1_000 }]);
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    // Mid-part: inside the second speech segment.
    await ctx.until(() => capture.emitted >= 16 * (300 + 4_000 + 1_200 + ctx.rand.int(1_500, 3_000)), 20_000, 5);
    const at1 = capture.emitted;
    await log.handle.label("x");
    await ctx.until(() => capture.emitted >= 16 * (300 + 4_000 + 1_200 + 5_000 + 1_200 + 3_000 + 1_200 + ctx.rand.int(1_000, 2_500)), 30_000, 5);
    const at2 = capture.emitted;
    await log.handle.label(null);
    await ctx.finish(tab, log, capture);
    await ctx.account();
    const l = ctx.ledger();
    const phrases = l.phrases.filter((p) => p.dictationId === log.handle.dictationId).sort((a, b) => a.part - b.part);
    const cuts = [...l.cuts.values()].filter((c) => c.dictationId === log.handle.dictationId).sort((a, b) => a.part - b.part);
    const near = (at) => cuts.find((c) => Math.abs(c.partStart + c.length - at) <= 3 * 320);
    const cut1 = near(at1);
    const cut2 = near(at2);
    ctx.expect("the open part is cut at label()", cut1 && cut2, `label at sample ${at1}: ${cut1 ? `part ${cut1.part} ends at ${cut1.partStart + cut1.length}` : "no cut there"}; label(null) at ${at2}: ${cut2 ? `part ${cut2.part} ends at ${cut2.partStart + cut2.length}` : "no cut there"}`);
    if (cut1 && cut2) {
      const wrong = phrases.filter((p) => (p.part > cut1.part && p.part <= cut2.part ? p.label !== "x" : p.label !== undefined)).map((p) => `${p.part}:${p.label ?? "-"}`);
      ctx.expect("later parts carry the label until it is cleared", wrong.length === 0, `${phrases.map((p) => `${p.part}:${p.label ?? "-"}`).join(" ")}`);
    }
    // saidAtMs: on every phrase, strictly increasing, within 50 ms of the audio clock.
    const without = phrases.filter((p) => !Number.isSafeInteger(p.saidAtMs));
    let increasing = true;
    for (let i = 1; i < phrases.length; i++) if (!(phrases[i].saidAtMs > phrases[i - 1].saidAtMs)) increasing = false;
    const off = phrases.filter((p) => Number.isSafeInteger(p.saidAtMs)).map((p) => ({ part: p.part, ms: p.saidAtMs - capture.frameTimes[Math.floor(p.start / 320)] }));
    const worst = off.reduce((m, o) => (Math.abs(o.ms) > Math.abs(m.ms) ? o : m), { part: -1, ms: 0 });
    ctx.expect("saidAtMs on every phrase, strictly increasing", phrases.length > 0 && without.length === 0 && increasing, `${phrases.length} phrase(s), ${without.length} without; increasing ${increasing}`);
    ctx.expect("saidAtMs within 50 ms of the audio clock", off.length > 0 && Math.abs(worst.ms) <= 50, `worst: part ${worst.part} ${worst.ms > 0 ? "+" : ""}${worst.ms} ms (lookBackMs ${ctx.cutting.lookBackMs}); all: ${off.map((o) => `${o.part}:${o.ms}`).join(" ")}`);
    await ctx.orphans(browser);
  },
};
