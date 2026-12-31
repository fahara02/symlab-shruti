// S21 Speaker turns: the scripted recogniser says who spoke each word of a part (two speakers,
// the first always saying more), the page labels some parts (`label("interviewer")`, later
// `label("guest")`, then none), and the hub has speakers on; the real hub's Kantha sidecar fails
// at once on every start, with a budget of 30 s. Every phrase is followed by its part's speakers,
// soon: a labelled part is all its label's speaker (the same speaker in every part, named by its
// role); an unlabelled part has the recogniser's runs, each label a new speaker; numbers never
// change; a viewer that attaches later (another browser) gets the last speakers of every part;
// and no phrase waits for speakers or for the failing sidecar.

import { wordsOfFirst } from "../recogniser.js";

/** The runs of a speakers message as `from-to:speaker`. */
const shown = (turns) => turns.map((t) => `${t.fromWord}-${t.toWord}:${t.speaker}`).join(" ");

export default {
  id: "S21",
  name: "Speaker turns from labels and the recogniser",
  hearing: () => ({ speakers: true }),
  hubOptions: () => ({ speakers: true }),
  async run(ctx) {
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.open(ctx.profileName, "speaker");
    const heard = [];
    log.handle.onSpeakers((speakers) => heard.push({ at: Date.now(), speakers }));
    const speech = (ms) => ({ kind: "speech", ms });
    const pause = (ms) => ({ kind: "pause", ms });
    const plan = [pause(300), speech(3_000), pause(1_200), speech(3_500), pause(1_200), speech(3_000), pause(1_200), speech(3_500), pause(1_200), speech(3_000), pause(1_000)];
    const sound = ctx.speech(plan);
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    // Each label in the pause before a speech: from there on the parts carry it.
    for (const [ms, label] of [[4_100, "interviewer"], [13_000, "guest"], [17_700, null]]) {
      await ctx.until(() => capture.emitted >= 16 * ms, 30_000, 5);
      await log.handle.label(label);
    }
    await ctx.finish(tab, log, capture);
    await ctx.account();
    const id = log.handle.dictationId;
    const phrases = ctx.ledger().phrases.filter((p) => p.dictationId === id && p.text).sort((a, b) => a.part - b.part);
    const kept = () => new Map(log.handle.speakers().map((s) => [s.part, s]));
    await ctx.until(() => phrases.every((p) => kept().has(p.part)), 15_000, 20);
    const byPart = kept();
    const without = phrases.filter((p) => !byPart.has(p.part)).map((p) => p.part);
    ctx.expect("every phrase has its speakers", phrases.length > 0 && without.length === 0, `${phrases.length} phrase(s), ${byPart.size} with speakers${without.length ? `; none for part(s) ${without.join(", ")}` : ""}`);
    ctx.expect("speakers reach the page through onSpeakers", heard.length >= byPart.size && heard.every((h) => byPart.has(h.speakers.part)), `${heard.length} heard`);

    // In order: a part's speakers after its phrase, in the tab's messages.
    const messages = log.messages.map((m) => m.message);
    const late = phrases.filter((p) => {
      const phraseAt = messages.findIndex((m) => m.kind === "event" && m.event.kind === "phrase" && m.event.phrase.part === p.part);
      const speakersAt = messages.findIndex((m) => m.kind === "speakers" && m.speakers.part === p.part);
      return speakersAt !== -1 && speakersAt < phraseAt;
    });
    ctx.expect("a part's speakers come after its phrase", late.length === 0, late.length ? `before the phrase: ${late.map((p) => p.part).join(", ")}` : `${phrases.length} part(s) in order`);

    // Who: a label's speaker for labelled parts; the recogniser's runs, new speakers, otherwise.
    const roles = new Map();
    const seen = new Set();
    const wrong = [];
    for (const p of phrases) {
      const s = byPart.get(p.part);
      if (!s) continue;
      const n = p.text.split(" ").length;
      const role = (speaker) => s.people.find((person) => person.speaker === speaker)?.role ?? null;
      if (p.label) {
        const want = roles.get(p.label) ?? s.speaker;
        roles.set(p.label, want);
        const right = s.speaker === want && role(want) === p.label && shown(s.turns) === `0-${n - 1}:${want}`;
        if (!right) wrong.push(`part ${p.part} (${p.label}): ${s.speaker} ${shown(s.turns)}`);
      } else {
        const first = wordsOfFirst(n);
        const [a, b] = [s.turns[0]?.speaker, s.turns[1]?.speaker];
        const want = first < n ? `0-${first - 1}:${a} ${first}-${n - 1}:${b}` : `0-${n - 1}:${a}`;
        const fresh = !seen.has(a) && !seen.has(b) && a !== b && role(a) === null && (b === undefined || role(b) === null);
        if (shown(s.turns) !== want || !fresh || s.speaker !== a) wrong.push(`part ${p.part}: ${s.speaker} ${shown(s.turns)} (${n} words)`);
      }
      for (const t of s.turns) seen.add(t.speaker);
    }
    ctx.expect("a label is one speaker everywhere; the recogniser's labels are new speakers", wrong.length === 0 && roles.size === 2, wrong.length ? wrong.slice(0, 4).join("; ") : `roles ${[...roles].map(([r, n]) => `${r}=${n}`).join(", ")}`);
    const named = new Map();
    const changed = [];
    for (const h of heard) for (const person of h.speakers.people) {
      if (named.has(person.speaker) && named.get(person.speaker) !== person.role) changed.push(person.speaker);
      named.set(person.speaker, person.role);
    }
    ctx.expect("speaker numbers never change", changed.length === 0, changed.length ? `changed: ${changed.join(", ")}` : `${named.size} speaker(s)`);

    // Nothing waits: phrases come as soon as they are heard, and speakers soon after them.
    const cutAt = new Map(ctx.observed.filter((o) => o.kind === "command" && o.command?.kind === "cut" && o.dictationId === id).map((o) => [o.command.part, o.at]));
    const phraseLag = phrases.map((p) => p.at - (cutAt.get(p.part) ?? p.at));
    const speakersLag = phrases.map((p) => (heard.find((h) => h.speakers.part === p.part)?.at ?? Infinity) - p.at);
    const worst = (list) => Math.max(0, ...list);
    ctx.expect("no phrase waits for speakers or the sidecar", worst(phraseLag) < 5_000 && worst(speakersLag) < 5_000, `cut to phrase at most ${worst(phraseLag)} ms, phrase to speakers at most ${worst(speakersLag)} ms (sidecar budget 30 s)`);

    // A viewer in another browser attaches later: the hub sends it the last speakers of each part.
    const other = await ctx.browser();
    const viewerTab = await other.openTab("V");
    const viewer = await viewerTab.attach(id, "viewer");
    const caughtUp = await ctx.until(() => viewer.handle.speakers().length >= byPart.size, 10_000, 20);
    const same = viewer.handle.speakers().every((s) => JSON.stringify(s) === JSON.stringify(byPart.get(s.part)));
    ctx.expect("a viewer attaching later gets the last speakers of every part", caughtUp && same, `${viewer.handle.speakers().length} of ${byPart.size}${same ? "" : ", not the same"}`);
    await ctx.orphans(browser);
  },
};
