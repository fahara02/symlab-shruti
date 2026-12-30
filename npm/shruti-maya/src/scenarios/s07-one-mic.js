// S7 One microphone, two dictations: two tabs on two dictations both try to speak; one takes over.

export default {
  id: "S7",
  name: "One microphone, two dictations",
  async run(ctx) {
    const browser = await ctx.browser();
    const a = await browser.openTab("A");
    const b = await browser.openTab("B");
    const logA = await a.open(ctx.profileName, "speaker");
    const logB = await b.open(ctx.profileName, "speaker");
    const soundA = ctx.talk(ctx.scale(12_000, 20_000));
    const soundB = ctx.talk(ctx.scale(8_000, 15_000));
    const capA = await a.speak(logA, soundA.samples, { speed: 1 });
    await ctx.sleep(ctx.rand.int(1_500, 3_000));
    const micElsewhere = await ctx.waitState(logB, "micElsewhere", 2_000);
    ctx.expect("the second dictation shows micElsewhere", micElsewhere !== null, `B shows ${ctx.stateKind(logB)}`);
    let plain = null;
    try {
      (await b.speak(logB, soundB.samples, { speed: 1, to: 3_200 })).halt("unexpected");
      plain = "accepted";
    } catch (error) {
      plain = error?.code ?? String(error);
    }
    ctx.expect("speaking into the second dictation is refused as micElsewhere", plain === "micElsewhere", `got ${plain}`);
    b.captures = b.captures.filter((c) => c.captured > 0);
    // B takes the microphone across dictations: A's dictation pauses at its exact sample.
    const began = Date.now();
    const capB = await b.speak(logB, soundB.samples, { speed: 1, takeOver: true });
    await ctx.until(() => capA.stoppedAt !== null, 2_000, 2);
    ctx.stops.push({ what: "takeover across dictations releases A's capture", ms: ctx.stopTook(capA, began) });
    const paused = await ctx.waitState(logA, ["paused", "micElsewhere"], 2_000);
    ctx.expect("takeover across dictations works", paused !== null && (await ctx.waitState(logB, "speaking", 2_000)) !== null, `A shows ${ctx.stateKind(logA)}, B shows ${ctx.stateKind(logB)}`);
    await ctx.finish(b, logB, capB);
    await ctx.account();
    const short = ctx.hearing.calls.filter((c) => c.length < 4_000);
    ctx.expect("no tail under 250 ms reaches a recogniser", short.length === 0, `${ctx.hearing.calls.length} call(s); shortest ${Math.min(...ctx.hearing.calls.map((c) => c.length))} samples`);
    await ctx.orphans(browser);
  },
};
