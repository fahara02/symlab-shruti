// The runner: one scenario, on one hub, with one seed. It builds the hub (fake or real), the
// scripted recogniser, the run's key and cut policy, gives the scenario a context of helpers, then
// adds the common checks and reports `{ id, hub, seed, status, checks, notes }`. Status: `ok`,
// `red`, `emulated` (passed, but some of it was emulated: see notes) or `skipped(reason)`.

import { seeded } from "./prng.js";
import { script } from "./recogniser.js";
import { FakeHub } from "./fake-hub.js";
import { startRealHub } from "./real-hub.js";
import { Browser } from "./browser.js";
import { speech, phrases } from "./sound.js";
import * as checks from "./checks.js";

/** The dictation cut policy of the scenarios (S1): parts of 1.5 s at least, a 300 ms look-back. */
export const DICTATION = { minPartMs: 1500, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000, lookBackMs: 300, lookBackMarginMs: 60 };

/** MAYA_TRACE=1: every check as it is made, on stderr. */
function trace(c) {
  if (process.env.MAYA_TRACE === "1" && c) process.stderr.write(`  [${c.ok === true ? "ok" : c.ok === false ? "RED" : "skip"}] ${c.name}: ${c.detail}\n`);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Errors no one handled, while a scenario runs (the page, the worker and Maya share a process). */
const unhandled = [];
let listening = false;
function listen() {
  if (listening) return;
  listening = true;
  // An error thrown by code of a tab or worker Maya killed (a crash, a browser restart) is not
  // seen by anyone in a browser: that scope is gone. Every other one counts.
  const fromDead = (error) => {
    const stack = String(error?.stack ?? "");
    for (const [id, scope] of globalThis.__mayaScopes ?? []) if (scope.dead && stack.includes(`?scope=${id}:`)) return true;
    return false;
  };
  process.on("unhandledRejection", (error) => fromDead(error) || unhandled.push({ error, at: Date.now() }));
  process.on("uncaughtException", (error) => fromDead(error) || unhandled.push({ error, at: Date.now() }));
}

/**
 * The errors of this run: those thrown in one of its own scopes, and those of no scope (Maya's or
 * the hub's code) while it ran. With both hubs at once, an error of no scope counts for both.
 */
function mine(errors, runCtx) {
  return errors
    .filter(({ error }) => {
      const ids = [...String(error?.stack ?? "").matchAll(/\?scope=([\w-]+):/g)].map((m) => m[1]);
      if (ids.length === 0) return true;
      return ids.some((id) => globalThis.__mayaScopes?.get(id)?.browser?.run === runCtx);
    })
    .map(({ error }) => error);
}

/** Deferred recounts of orphan rows (+180 s, scaled in the fast profile), awaited at the end. */
export const recounts = [];

export async function runScenario(scenario, { hub: hubKind, seed, profile = "fast", run = 0 }) {
  listen();
  const fast = profile !== "full";
  const rand = seeded(seed, `${scenario.id}#${run}`);
  const result = { id: scenario.id, name: scenario.name, hub: hubKind, seed, run, profile, status: "ok", checks: [], notes: [], emulated: [] };
  if (scenario.hubs && !scenario.hubs.includes(hubKind)) {
    result.status = `skipped(${scenario.skipReason?.[hubKind] ?? `runs on the ${scenario.hubs.join(" and ")} hub only`})`;
    return result;
  }
  if (hubKind === "real" && !process.env.SHRUTI_SERVER) {
    result.status = "skipped(SHRUTI_SERVER not set)";
    return result;
  }
  const errorsBefore = unhandled.length;
  const observed = [];
  const ctx = {
    scenario,
    seed,
    rand,
    fast,
    profile,
    hubKind,
    run,
    observed,
    stops: [],
    browsers: [],
    micErrors: 0,
    started: Date.now(),
    scale: (fastValue, fullValue) => (fast ? fastValue : fullValue),
    note: (text) => result.notes.push(text),
    emulated: (what) => result.emulated.push(what),
    check: (c) => trace(result.checks.push(c) && c),
    ok: (name, detail) => ctx.check(checks.ok(name, detail)),
    red: (name, detail) => ctx.check(checks.red(name, detail)),
    expect: (name, cond, detail) => ctx.check(cond ? checks.ok(name, detail) : checks.red(name, detail)),
    skip: (name, reason) => ctx.check(checks.skipped(name, reason)),
    sleep,
  };
  ctx.hearing = script(rand.fork("recogniser"), scenario.hearing?.(ctx) ?? {});
  ctx.cutting = scenario.cutting?.(ctx) ?? DICTATION;
  ctx.key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  ctx.profileName = "maya";
  const hubOptions = scenario.hubOptions?.(ctx) ?? {};
  const runCtx = {
    observe: (event) => observed.push({ at: Date.now(), ...event }),
    cutting: ctx.cutting,
    // Sankshep, when the scenario turns it on: the browser's option, and Ison says it can encode.
    sankshep: scenario.sankshep?.(ctx) ?? null,
    profile: ctx.profileName,
    key: ctx.key,
  };
  try {
    if (hubKind === "fake") {
      ctx.hub = new FakeHub(rand.fork("hub"), ctx.hearing, { expiryMs: (hubOptions.expirySeconds ?? 120) * 1000 });
      ctx.hub.wordList = hubOptions.words ?? [];
      ctx.hub.sankshep = hubOptions.sankshep === true;
      ctx.hub.speakers = hubOptions.speakers === true;
      // The fake hub hands its word list to the script like the real hub's http-json word_list.
      const make = ctx.hub.make.bind(ctx.hub);
      ctx.hub.make = (p) => Object.assign(make(p), { wordList: hubOptions.words ?? [], hearUnvoiced: hubOptions.hearUnvoiced ?? "ask" });
    } else ctx.hub = await startRealHub(ctx, hubOptions);
    runCtx.hub = ctx.hub;
    ctx.runCtx = runCtx;
    /** A started browser profile, closed with the run. */
    ctx.browser = async (o = {}) => {
      const b = await new Browser(runCtx, { name: `${scenario.id.toLowerCase()}b${ctx.browsers.length + 1}`, ...o }).start();
      ctx.browsers.push(b);
      return b;
    };
    ctx.speech = (segments, o) => speech(rand.fork(`sound${ctx.soundCount = (ctx.soundCount ?? 0) + 1}`), segments, o);
    ctx.phrases = (totalMs, o) => phrases(rand.fork(`plan${ctx.planCount = (ctx.planCount ?? 0) + 1}`), totalMs, o);
    ctx.until = async (cond, ms, step = 20) => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        if (await cond()) return true;
        await sleep(step);
      }
      return Boolean(await cond());
    };
    ctx.tabs = () => ctx.browsers.flatMap((b) => [...b.tabs, ...(b.closedTabs ?? [])]);
    ctx.ledger = () => checks.ledger(ctx.allTabs ?? ctx.tabs(), observed);
    /** Samples every worker of the run took into parts (live, dead, before a restart). */
    ctx.taken = async () => {
      let sum = 0;
      for (const b of ctx.browsers) for (const w of b.allWorkers) sum += w.coordinator()?.stats.partsSentSamples ?? 0;
      return sum;
    };
    /** Samples every worker discarded as silent parts (voicedRule "share"). */
    ctx.silent = () => {
      let sum = 0;
      for (const b of ctx.browsers) for (const w of b.allWorkers) sum += w.coordinator()?.stats.silentSamples ?? 0;
      return sum;
    };
    ctx.workerErrors = () => {
      let sum = 0;
      for (const b of ctx.browsers) for (const w of b.allWorkers) sum += w.coordinator()?.stats.workerErrors ?? 0;
      return sum;
    };
    /** Stops a tab's capture through the engine (stopSpeaking) and measures it. */
    ctx.stopSpeaking = async (tab, log, what = "stopSpeaking") => {
      const capture = tab.captures.at(-1);
      const began = Date.now();
      await log.handle.stopSpeaking();
      const replied = Date.now() - began;
      await ctx.until(() => capture?.stoppedAt !== null || !capture?.live, 1_000, 2);
      const released = capture?.stoppedAt ? capture.stoppedAt - began : replied;
      ctx.stops.push({ what, ms: Math.max(replied, released) });
    };
    /** Waits until the hub ended every part taken (H = K) or `ms` passed. */
    ctx.settle = async (_tabs, ms = 20_000) => {
      const taken = () => ctx.taken();
      let last = null;
      await ctx.until(async () => {
        const l = ctx.ledger();
        const acc = checks.accounting({ ledger: l, taken: await taken(), captures: ctx.captures(), silent: ctx.silent(), losses: ctx.losses, breaks: ctx.breaks })[0];
        last = acc;
        return acc.ok;
      }, ms, 50);
      return last;
    };
    ctx.captures = () => ctx.tabs().flatMap((t) => t.captures);
    /** The ms from `began` until the capture stopped (the page let its microphone go), or null. */
    ctx.stopTook = (capture, began) => (capture?.stoppedAt ? capture.stoppedAt - began : null);
    /**
     * Speech ends: the person presses stop half a second before the sound runs out (a measured
     * stop), or the capture already ended.
     */
    ctx.finish = async (tab, log, capture, ms = 120_000) => {
      const end = capture.to - capture.from - 8_000;
      await ctx.until(() => !capture.live || capture.emitted >= end, ms, 20);
      if (capture.live) await ctx.stopSpeaking(tab, log);
    };
    /** Waits until a handle's state is one of `kinds`; resolves with the ms it took, or null. */
    ctx.waitState = async (log, kinds, ms) => {
      const began = Date.now();
      const list = Array.isArray(kinds) ? kinds : [kinds];
      const reached = await ctx.until(() => list.includes(log.handle.state()?.kind), ms, 5);
      return reached ? Date.now() - began : null;
    };
    ctx.stateKind = (log) => log.handle.state()?.kind;
    /** Waits until the link is back (the state is neither offline nor connecting); ms or null. */
    ctx.waitOnline = async (log, ms) => {
      const began = Date.now();
      const back = await ctx.until(() => !["offline", "connecting"].includes(ctx.stateKind(log)), ms, 5);
      return back ? Date.now() - began : null;
    };
    /** Speech of about `ms`, phrases and pauses. */
    ctx.talk = (ms, o) => ctx.speech(ctx.phrases(ms, o));
    /** Orphan rows: none within 10 s; a recount later (+180 s, +18 s in the fast profile). */
    ctx.orphans = async (browser, { within = 10_000, label = "" } = {}) => {
      const began = Date.now();
      const empty = await ctx.until(() => checks.rowsOf(browser).length === 0, within, 25);
      const rows = checks.rowsOf(browser);
      ctx.expect(`zero orphan rows at +10 s${label}`, empty, empty ? `empty after ${Date.now() - began} ms` : `${rows.length} row(s) left: ${rows.slice(0, 4).map((r) => `${r.dictationId}/${r.part}@${r.offset}:${r.kind}`).join(", ")}`);
      const later = fast ? 18_000 : 180_000;
      const name = `zero orphan rows at +${fast ? "18 s (fast profile, +180 s scaled)" : "180 s"}${label}`;
      const hub = ctx.hub;
      recounts.push({ due: began + later, result, name, count: () => checks.rowsOf(browser).length, close: async () => {
        browser.close();
        if (--hub.keeps === 0) await hub.stop?.().catch(() => {});
      } });
      hub.keeps = (hub.keeps ?? 0) + 1;
      browser.keep = true;
    };

    /**
     * The accounting checks now (after the hub ended every part, or 15 s). A scenario with marks
     * sets `ctx.losses` (the gaps it expects reported missing) and `ctx.breaks` first.
     */
    ctx.account = async (ms = ctx.settleMs ?? 15_000) => {
      ctx.accounted = true;
      await ctx.settle(null, ms);
      for (const c of checks.accounting({ ledger: ctx.ledger(), taken: await ctx.taken(), captures: ctx.captures(), silent: ctx.silent(), losses: ctx.losses, breaks: ctx.breaks })) ctx.check(c);
    };

    await scenario.run(ctx);

    // The common checks every scenario gets, unless it said otherwise.
    const tabs = ctx.allTabs ?? ctx.tabs();
    if (!scenario.noAccounting && !ctx.accounted) await ctx.account();
    ctx.check(checks.truthful(tabs, { micErrors: ctx.micErrors }));
    ctx.check(checks.noUnhandled(mine(unhandled.slice(errorsBefore), runCtx), ctx.workerErrors()));
    ctx.check(checks.boundedStop(ctx.stops));
    if (hubKind === "real" && ctx.hub.crashed().length > 0) ctx.red("hub never crashes", ctx.hub.crashed().map((e) => `exit ${e.code} ${e.signal ?? ""}`).join(", ") + ` ${ctx.hub.stderr.slice(-600)}`);
  } catch (error) {
    // A hub that cannot run the scenario at all (built without a feature it needs) skips it.
    if (error?.mayaSkip) result.skipped = error.mayaSkip;
    else result.checks.push(checks.red("scenario ran to its end", String(error?.stack ?? error).split("\n").slice(0, 4).join(" | ")));
  } finally {
    for (const b of ctx.browsers) if (!b.keep) b.close();
    // A hub with recounts still to come stays up until the last of them (awaitRecounts).
    if (!ctx.hub?.keeps) await ctx.hub?.stop?.().catch(() => {});
  }
  finish(result);
  if (result.skipped) result.status = `skipped(${result.skipped})`;
  return result;
}

/** A result's status from its checks. */
export function finish(result) {
  const failed = result.checks.filter((c) => c.ok === false);
  if (failed.length > 0) result.status = "red";
  else if (result.emulated.length > 0) result.status = "emulated";
  else result.status = "ok";
  return result;
}

/** Waits for the deferred recounts and adds them to their results. */
export async function awaitRecounts() {
  while (recounts.length > 0) {
    const next = recounts.shift();
    const wait = next.due - Date.now();
    if (wait > 0) await sleep(wait);
    const n = next.count();
    next.result.checks.push(n === 0 ? checks.ok(next.name, "still empty") : checks.red(next.name, `${n} row(s) came back`));
    await next.close();
    finish(next.result);
  }
}
