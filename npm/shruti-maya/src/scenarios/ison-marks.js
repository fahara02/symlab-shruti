// What S17, S18 and S19 share: one tab speaks through an Ison 1.4-style capture that sends a mark
// mid-part, and the checks that the mark is accounted for in the parts: the open part ends at the
// mark's exact sample (no silent splice), the next part starts at the very next sample of the
// capture, or after a gap's samples, which are reported missing (no silent padding), and says why
// (`segment`, on its command and on the hub's event for it).

import { RATE, FRAME } from "../sound.js";

/** Speech with a long stretch in the middle, where the mark falls mid-part. */
function plan(ctx) {
  const first = ctx.rand.int(3_500, 4_500);
  const middle = 6_500;
  const segments = [{ kind: "pause", ms: 300 }, { kind: "speech", ms: first }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: middle }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: ctx.rand.int(2_500, 3_500) }, { kind: "pause", ms: 1_000 }];
  // Inside the middle stretch, 2 to 4 s in, never on a frame's edge (the frame before is short).
  const at = ((300 + first + 1_200 + ctx.rand.int(2_000, 4_000)) * RATE) / 1000 + ctx.rand.int(1, FRAME - 1);
  return { sound: ctx.speech(segments), at };
}

/**
 * One tab speaks with `mark` at a drawn sample mid-part (`lost`: source samples a gap passes
 * over; `pauseMs`: wall time with no frame; `after`: more marks at the same sample). Resolves once
 * the sound ran out and the hub ended every part.
 */
export async function speakWithMark(ctx, mark, { lost = 0, pauseMs = 0, after = [] } = {}) {
  const browser = await ctx.browser();
  const tab = await browser.openTab("A");
  const log = await tab.open(ctx.profileName, "speaker");
  const { sound, at } = plan(ctx);
  const marks = [{ at, mark, lost, pauseMs }, ...after.map((m) => ({ at, mark: m }))];
  const capture = await tab.speak(log, sound.samples, { speed: 2, marks });
  await ctx.until(() => !capture.live, 60_000, 20);
  return { browser, tab, log, capture, at };
}

/** The parts the client sent for a dictation, the first cut or discard of each, by part. */
export function sentParts(ctx, dictationId) {
  const parts = new Map();
  for (const o of ctx.observed) {
    const c = o.command;
    if (o.kind !== "command" || o.dictationId !== dictationId || (c?.kind !== "cut" && c?.kind !== "discard")) continue;
    if (!parts.has(c.part)) parts.set(c.part, c);
  }
  return [...parts.values()].sort((a, b) => a.part - b.part);
}

/** The hub's ending of a part (phrase, notHeard or discarded), as its sessions heard it. */
function endingOf(l, dictationId, part) {
  const phrase = l.phrases.find((p) => p.dictationId === dictationId && p.part === part);
  if (phrase) return { kind: "phrase", segment: phrase.segment };
  const notHeard = l.notHeard.find((n) => n.dictationId === dictationId && n.part === part);
  if (notHeard) return { kind: "notHeard", segment: notHeard.segment };
  const discarded = l.discarded.find((d) => d.dictationId === dictationId && d.part === part);
  if (discarded) return { kind: "discarded", segment: discarded.segment };
  return null;
}

/** A value as JSON with its keys in order (the real hub sorts them), to compare by. */
const show = (value) => JSON.stringify(value && typeof value === "object" ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1))) : (value ?? null));

/**
 * The checks of a mark at capture sample `at`: `segment`, what the next part must say; `lost`,
 * the samples of a gap. Sets the losses the common accounting expects before it runs.
 */
export async function markChecks(ctx, { log, at, segment, lost = 0 }) {
  const id = log.handle.dictationId;
  // The dictation's clock starts at 0 with this capture: the mark is at `at` on it.
  const settled = () => {
    const parts = sentParts(ctx, id);
    const before = parts.filter((c) => c.partStart + (c.length ?? 0) <= at);
    const lostPart = lost > 0 && before.length > 0 ? before.at(-1).part + 1 : null;
    return { parts, before, lostPart };
  };
  await ctx.until(() => !ctx.captures().some((c) => c.live), 5_000, 20);
  // The commands are seen once answered: wait for the part after the mark.
  await ctx.until(() => sentParts(ctx, id).some((c) => c.partStart >= at), 10_000, 20);
  let { parts, before, lostPart } = settled();
  if (lost > 0 && lostPart !== null) {
    // As the hub's core: the missing range runs from where the last cut part before it ended
    // (a discard moves nothing) to where the next part starts.
    const cutBefore = before.filter((c) => c.kind === "cut");
    const from = cutBefore.length > 0 ? Math.max(...cutBefore.map((c) => c.partStart + c.length)) : 0;
    ctx.losses = [{ dictationId: id, part: lostPart, from, to: at + lost }];
  }
  ctx.breaks = 1;
  await ctx.account();
  ({ parts, before, lostPart } = settled());
  const last = before.at(-1);
  const next = parts.find((c) => c.part > (last?.part ?? -1));
  const ends = last ? last.partStart + last.length : null;
  ctx.expect("the open part ends at the mark's exact sample", ends === at, `mark at ${at}; parts ${parts.map((c) => `${c.part}:${c.partStart}+${c.length}`).join(" ")}`);
  const wantPart = (last?.part ?? -1) + (lost > 0 ? 2 : 1);
  const startsRight = next && next.part === wantPart && next.partStart === at + lost;
  ctx.expect(lost > 0 ? "the next part starts after the lost samples, one part number left for them" : "the next part starts at the next sample: nothing padded, no part number skipped", startsRight, `wanted part ${wantPart} at ${at + lost}; got ${next ? `${next.part} at ${next.partStart}` : "none"}`);
  ctx.expect("the next part's command says its segment", next && show(next.segment) === show(segment), `wanted ${show(segment)}; got ${show(next?.segment)}`);
  const ending = next ? endingOf(ctx.ledger(), id, next.part) : null;
  ctx.expect("the hub's event for the next part says its segment", ending && show(ending.segment) === show(segment), `wanted ${show(segment)} on its ${ending?.kind ?? "ending"}; got ${show(ending?.segment)}`);
  if (lost > 0) {
    const l = ctx.ledger();
    const missing = l.missing.filter((m) => m.dictationId === id);
    const exact = missing.length === 1 && missing[0].part === lostPart && missing[0].last === lostPart && missing[0].to === at + lost;
    ctx.expect("the gap is reported missing, with where it ends", exact, `wanted part ${lostPart} up to ${at + lost}; got ${missing.map((m) => `${m.part}-${m.last} ${m.from}..${m.to}`).join(", ") || "no missing event"}`);
    const sounds = ctx.observed.filter((o) => o.kind === "sound" && o.dictationId === id && o.part === lostPart);
    ctx.expect("no sound is sent for the lost samples", sounds.length === 0, `${sounds.length} sound message(s) for part ${lostPart}`);
  }
}
