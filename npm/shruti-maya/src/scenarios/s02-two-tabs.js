// S2 Two tabs, one dictation: B attaches, B takes over, the speaker tab closes, A closes.
// S6 runs the same steps with SharedWorker unavailable (a dedicated worker per tab).

export async function twoTabs(ctx, { sharedWorker }) {
  const browser = await ctx.browser({ sharedWorker });
  const a = await browser.openTab("A");
  const sound = ctx.talk(ctx.scale(14_000, 30_000));
  const logA = await a.open(ctx.profileName, "speaker");
  const id = logA.handle.dictationId;
  const capA = await a.speak(logA, sound.samples, { speed: 1, to: sound.samples.length });
  await ctx.sleep(ctx.rand.int(1_500, 2_500));
  // B attaches: it shows speakerElsewhere.
  const b = await browser.openTab("B");
  const logB = await b.attach(id, "speaker");
  const elsewhere = await ctx.waitState(logB, "speakerElsewhere", 3_000);
  ctx.expect("B shows speakerElsewhere", elsewhere !== null, `B shows ${ctx.stateKind(logB)}`);
  // A plain speak() from B while A holds the speaker: a typed speakerElsewhere, never an error.
  let plain = null;
  try {
    const refused = await b.speak(logB, sound.samples, { speed: 1, from: 0, to: 3_200 });
    refused.halt("unexpected");
    plain = "accepted";
  } catch (error) {
    plain = error?.code ?? String(error);
  }
  ctx.expect("a plain speak() beside the speaker is refused as speakerElsewhere", plain === "speakerElsewhere", `got ${plain}`);
  b.captures = b.captures.filter((c) => c.captured > 0);
  // A third tab sees the right state.
  const c = await browser.openTab("C");
  const logC = await c.attach(id, "viewer");
  const viewing = await ctx.waitState(logC, ["viewing"], 3_000);
  ctx.expect("a third tab (viewer) shows viewing", viewing !== null, `C shows ${ctx.stateKind(logC)}`);
  await ctx.sleep(ctx.rand.int(800, 1_500));
  // B takes over: A shows replaced and lets its microphone go.
  const second = ctx.talk(ctx.scale(8_000, 15_000));
  const began = Date.now();
  const capB = await b.speak(logB, second.samples, { speed: 1, takeOver: true, endWhenDone: true });
  await ctx.until(() => capA.stoppedAt !== null, 2_000, 2);
  ctx.stops.push({ what: "takeover releases A's microphone", ms: ctx.stopTook(capA, began) });
  const replaced = await ctx.waitState(logA, "replaced", 2_000);
  ctx.expect("after takeover A shows replaced", replaced !== null, `A shows ${ctx.stateKind(logA)}`);
  ctx.expect("after takeover A's microphone is released", capA.stoppedAt !== null && !capA.live, capA.stoppedAt ? `released ${capA.stoppedAt - began} ms after the takeover` : "A still captures");
  const speaking = await ctx.waitState(logB, "speaking", 2_000);
  ctx.expect("B speaks after the takeover", speaking !== null, `B shows ${ctx.stateKind(logB)}`);
  await ctx.sleep(ctx.rand.int(2_000, 3_000));
  // The speaker tab (B) closes: A and C show speakerGone within 1 s.
  const closing = Date.now();
  let closeError = null;
  const closed = b.close().catch((error) => {
    closeError = error;
  });
  const goneA = await ctx.waitState(logA, "speakerGone", 3_000);
  const goneC = await ctx.waitState(logC, "speakerGone", 1_000);
  await closed;
  ctx.stops.push({ what: "speaker tab close stops its capture", ms: ctx.stopTook(capB, closing) });
  ctx.expect("the speaker tab closed without an error", closeError === null, closeError ? String(closeError?.stack ?? closeError).split("\n").slice(0, 2).join(" | ") : "closed");
  ctx.expect("when the speaker tab closes, the other shows speakerGone within 1 s", goneA !== null && goneA <= 1_000, `A ${goneA ?? "never"} ms (${ctx.stateKind(logA)})`);
  ctx.note(`viewer C after the speaker tab closed: ${ctx.stateKind(logC)}${goneC !== null ? ` (${goneC} ms)` : ""}`);
  return { browser, a, b, c, logA, logB, logC };
}

export default {
  id: "S2",
  name: "Two tabs, one dictation",
  async run(ctx) {
    const { browser, a } = await twoTabs(ctx, { sharedWorker: true });
    await ctx.account();
    await ctx.orphans(browser);
    // A closes last.
    let error = null;
    await a.close().catch((e) => {
      error = e;
    });
    ctx.expect("A closes without an error", error === null, error ? String(error) : "closed");
  },
};
