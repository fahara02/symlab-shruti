// The common pass criteria of docs/maya-scenarios.md as reusable checks. Each returns
// `{ name, ok, detail }`; a check that cannot be made returns `skipped` with its reason (never ok).
//
// Sample accounting, per run (re-homes followed by `rehomedFrom`):
//   captured C  = samples the emulated captures handed to the worker;
//   taken K     = samples the worker took into parts (its `partsSentSamples`, scraps of discarded
//                 tails taken back out);
//   heard H     = samples of the parts that ended at the hub: phrases, notHeard, and parts
//                 without a voice whose cut the hub took (they end quietly, with no event).
//   Zero loss: H = K, no `missing` event, and C - K (discarded tails and frames in flight at a
//   stop the worker made) at most TAIL_MAX per capture.
//   A scenario whose capture reports a gap (Ison 1.4's marks) names the loss it expects:
//   `losses`, each `{ dictationId, part, from, to }`. Then the `missing` events must be exactly
//   those (the same part, the same range): a loss never reported, or reported elsewhere, is red.
//   `breaks`: capture segments ended by marks; each may leave one more scrap of a tail.

import { FRAME } from "./sound.js";

/** A last part shorter than this is dropped as a scrap (shruti-browser's TAIL_SAMPLES_MIN). */
export const TAIL_SAMPLES_MIN = 4_000;
/** Per capture: a scrap of a tail plus a few frames in flight when the worker stopped it. */
export const TAIL_MAX = TAIL_SAMPLES_MIN + 4 * FRAME;

export const ok = (name, detail = "") => ({ name, ok: true, detail });
export const red = (name, detail) => ({ name, ok: false, detail });
export const skipped = (name, reason) => ({ name, ok: null, skipped: reason, detail: reason });

/** The logical place of a part: where it was first cut. */
export function placeOf(dictationId, part, rehomedFrom) {
  return rehomedFrom ? `${rehomedFrom.dictationId}/${rehomedFrom.part}` : `${dictationId}/${part}`;
}

/**
 * What the hub said, from every tab's messages, each event once (by dictation and seq), and the
 * commands the client sent (from the tap).
 */
export function ledger(tabs, observed) {
  const events = new Map();
  for (const tab of tabs) {
    for (const log of tab.handles) {
      for (const { message, dictationId, at } of log.messages) {
        if (message.kind !== "event") continue;
        const key = `${dictationId}#${message.event.seq}`;
        if (!events.has(key)) events.set(key, { dictationId, event: message.event, at, tab: tab.label });
      }
    }
  }
  const phrases = [];
  const notHeard = [];
  const missing = [];
  const discarded = [];
  for (const { dictationId, event, at, tab } of events.values()) {
    if (event.kind === "phrase") phrases.push({ dictationId, at, tab, ...event.phrase });
    else if (event.kind === "notHeard") notHeard.push({ dictationId, at, ...event.notHeard });
    else if (event.kind === "missing") missing.push({ dictationId, at, ...event.missing });
    else if (event.kind === "discarded") discarded.push({ dictationId, at, ...event, kind: undefined, seq: undefined });
  }
  const cuts = new Map();
  const voiceless = new Map();
  for (const o of observed) {
    if (o.kind !== "command" || o.command?.kind !== "cut") continue;
    const key = `${o.dictationId}/${o.command.part}`;
    if (!cuts.has(key)) cuts.set(key, { dictationId: o.dictationId, ...o.command });
    const took = o.answer?.kind === "taken" || o.answer?.kind === "alreadyHad";
    if (o.command.voiced === false && took) {
      const place = placeOf(o.dictationId, o.command.part, o.command.rehomedFrom);
      if (!voiceless.has(place)) voiceless.set(place, o.command.length);
    }
  }
  return { phrases, notHeard, missing, discarded, cuts, voiceless, events: [...events.values()] };
}

/** The `missing` events against the losses a scenario expects: what is wrong, or nothing. */
export function unexpectedMissing(missing, losses) {
  const wrong = [];
  const key = (m) => `${m.dictationId}/${m.part}-${m.last ?? m.part} ${m.from}..${m.to}`;
  const want = new Set(losses.map((x) => key({ ...x, last: x.part })));
  const got = new Set(missing.map(key));
  for (const k of got) if (!want.has(k)) wrong.push(`missing ${k} not a reported gap`);
  for (const k of want) if (!got.has(k)) wrong.push(`gap ${k} never reported missing`);
  return wrong;
}

/** Zero loss and zero duplicates. `taken`: the workers' partsSentSamples; `captures`: every capture. */
export function accounting({ ledger: l, taken, captures, silent = 0, losses = null, breaks = 0 }) {
  const out = [];
  const heard = new Map();
  const dups = [];
  for (const p of l.phrases) {
    const place = placeOf(p.dictationId, p.part, p.rehomedFrom);
    if (heard.has(place)) dups.push(`${place} (phrase twice: ${p.dictationId}/${p.part})`);
    else heard.set(place, p.length);
  }
  for (const n of l.notHeard) {
    const cut = l.cuts.get(`${n.dictationId}/${n.part}`);
    const place = placeOf(n.dictationId, n.part, cut?.rehomedFrom);
    if (heard.has(place)) dups.push(`${place} (notHeard after an end)`);
    else heard.set(place, n.length);
  }
  // A part without a voice ends quietly once its cut is taken, unless the hub heard it anyway
  // (the real hub asks a recogniser about any part long enough): then its event counts.
  for (const [place, length] of l.voiceless) if (!heard.has(place)) heard.set(place, length);
  const H = [...heard.values()].reduce((a, b) => a + b, 0);
  const C = captures.reduce((a, c) => a + c.captured, 0);
  const K = taken;
  // Parts discarded on the device as silent (voicedRule "share") are neither taken nor lost.
  const tails = C - K - silent;
  const tailMax = TAIL_MAX * (Math.max(1, captures.length) + breaks);
  const lost = losses ? losses.reduce((a, x) => a + (x.to - x.from), 0) : 0;
  const detail = `captured ${C}, taken ${K}, heard ${H} (phrases ${l.phrases.length}, notHeard ${l.notHeard.length}, voiceless ${l.voiceless.size})${silent ? `, discarded as silent ${silent}` : ""}, tails ${tails} over ${captures.length} capture(s)${losses ? `, reported lost ${lost} in ${losses.length} gap(s)` : ""}`;
  const name = losses ? "sample accounting (loss only where reported)" : "zero loss (sample accounting)";
  const wrongMissing = losses ? unexpectedMissing(l.missing, losses) : l.missing.map((m) => `${m.dictationId}/${m.part}-${m.last}`);
  if (H === K && wrongMissing.length === 0 && tails >= 0 && tails <= tailMax) out.push(ok(name, detail));
  else {
    const why = [];
    if (H !== K) why.push(`heard ${H} != taken ${K} (${H < K ? "lost" : "extra"} ${Math.abs(K - H)} samples)`);
    if (wrongMissing.length) why.push(losses ? wrongMissing.join(", ") : `missing parts: ${wrongMissing.join(", ")}`);
    if (tails < 0 || tails > tailMax) why.push(`captured minus taken ${tails} outside 0..${tailMax}`);
    out.push(red(name, `${why.join("; ")}; ${detail}`));
  }
  // Per part: the phrase is as long as the cut the client sent for it.
  const short = [];
  for (const p of l.phrases) {
    const cut = l.cuts.get(`${p.dictationId}/${p.part}`);
    if (cut && cut.length !== p.length) short.push(`${p.dictationId}/${p.part}: phrase ${p.length}, cut ${cut.length}`);
  }
  out.push(short.length === 0 ? ok("every part whole", `${l.phrases.length} phrase(s) match their cuts`) : red("every part whole", short.slice(0, 5).join("; ")));
  // The same sound committed twice across a re-home: phrases of one digest in more than one
  // dictation, one of them a moved part. (Two parts of one dictation may hold the same samples,
  // digital silence say: that is not a duplicate.)
  const bySha = new Map();
  for (const p of l.phrases) {
    if (!p.soundSha256) continue;
    const list = bySha.get(p.soundSha256) ?? [];
    list.push(p);
    bySha.set(p.soundSha256, list);
  }
  const twice = [...bySha.values()]
    .filter((list) => new Set(list.map((p) => p.dictationId)).size > 1 && list.some((p) => p.rehomedFrom))
    .map((list) => list.map((p) => `${p.dictationId}/${p.part}`));
  const withSha = l.phrases.filter((p) => p.soundSha256).length;
  if (dups.length > 0 || twice.length > 0) out.push(red("zero duplicates", [...dups, ...twice.map((list) => `soundSha256 committed ${list.length}x: ${list.join(", ")}`)].slice(0, 6).join("; ")));
  else out.push(ok("zero duplicates", `${l.phrases.length} phrase(s), ${withSha} with soundSha256, none twice`));
  return out;
}

/** The rows of `owner` left in a browser's journal. */
export function rowsOf(browser, owner = "person-a") {
  return browser.rows().filter((r) => r.owner === owner);
}

/** Every state a tab showed is true: no micFailed without a microphone error. */
export function truthful(tabs, { micErrors = 0 } = {}) {
  const lies = [];
  for (const tab of tabs) {
    for (const log of tab.handles) {
      for (const { state, at } of log.states) {
        if (state?.kind === "micFailed" && micErrors === 0) lies.push(`${tab.label}: micFailed (${state.code}) with no microphone error at ${at}`);
      }
      const last = log.states.at(-1)?.state;
      // A closed, crashed or hung page shows nothing any more: its last state is not judged.
      if (!tab.alive || tab.scope?.frozen) continue;
      const live = tab.captures.some((c) => c.live);
      if (last?.kind === "speaking" && !live) lies.push(`${tab.label}: shows speaking with no live capture`);
    }
  }
  return lies.length === 0 ? ok("truthful state", "no state without its cause") : red("truthful state", lies.slice(0, 4).join("; "));
}

/** No unhandled rejections or errors in the process (page and worker run here), none counted by a worker. */
export function noUnhandled(errors, workerErrors = 0) {
  if (errors.length === 0 && workerErrors === 0) return ok("no unhandled errors");
  return red("no unhandled errors", [...errors.slice(0, 3).map((e) => String(e?.stack ?? e).split("\n").slice(0, 3).join(" | ")), workerErrors ? `workerErrors ${workerErrors}` : ""].filter(Boolean).join("; "));
}

/** Stops measured by the scenario: each at most 200 ms. */
export function boundedStop(stops, limitMs = 200) {
  if (stops.length === 0) return skipped("bounded stop", "no stop of a live capture in this scenario");
  const slow = stops.filter((s) => s.ms === null || s.ms > limitMs);
  const detail = stops.map((s) => `${s.what} ${s.ms === null ? "never" : `${s.ms} ms`}`).join(", ");
  return slow.length === 0 ? ok("bounded stop", detail) : red("bounded stop", `over ${limitMs} ms: ${detail}`);
}
