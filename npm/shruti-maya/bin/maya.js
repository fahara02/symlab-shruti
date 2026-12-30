#!/usr/bin/env node
// Maya: runs the scenarios of docs/maya-scenarios.md, seeded, against the fake hub, the real hub
// (SHRUTI_SERVER), or both, and prints a table. Exit code 1 on any red result.
//
//   node bin/maya.js [--scenario S5[,S6]] [--seed 42] [--hub fake|real|both] [--profile fast|full] [--jobs 2] [--json] [--matrix]
//
// A red result prints `seed=<n> scenario=<id> hub=<hub>`: the same command with that seed and
// scenario runs it again the same way. MAYA_FULL=1 is --profile full.

import { runScenario, awaitRecounts } from "../src/run.js";
import { runSeed } from "../src/prng.js";
import { SCENARIOS, MATRIX } from "../src/scenarios/index.js";

function parse(argv) {
  const o = { scenarios: null, seed: 1, jobs: 1, hub: "fake", profile: process.env.MAYA_FULL === "1" ? "full" : "fast", json: false, matrix: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const value = () => {
      const v = argv[++i];
      if (v === undefined) throw new Error(`${a} needs a value`);
      return v;
    };
    if (a === "--scenario") o.scenarios = value().split(",").map((s) => s.trim().toUpperCase());
    else if (a === "--seed") o.seed = Number(value());
    else if (a === "--hub") o.hub = value();
    else if (a === "--profile") o.profile = value();
    else if (a === "--json") o.json = true;
    else if (a === "--jobs") o.jobs = Number(value());
    else if (a === "--matrix") o.matrix = true;
    else if (a === "--help" || a === "-h") o.help = true;
    else throw new Error(`unknown argument ${a}`);
  }
  if (!Number.isSafeInteger(o.seed) || o.seed < 0 || o.seed > 0xffffffff) throw new Error("--seed: a whole number from 0 to 4294967295");
  if (!["fake", "real", "both"].includes(o.hub)) throw new Error("--hub: fake, real or both");
  if (!["fast", "full"].includes(o.profile)) throw new Error("--profile: fast or full");
  if (!Number.isSafeInteger(o.jobs) || o.jobs < 1 || o.jobs > 8) throw new Error("--jobs: 1 to 8");
  return o;
}

function table(results) {
  const rows = results.map((r) => [r.id + (r.runs > 1 ? `x${r.runs}` : ""), r.hub, r.status, String(r.seed), r.summary]);
  const head = ["scenario", "hub", "result", "seed", "checks"];
  const width = head.map((h, i) => Math.max(h.length, ...rows.map((row) => Math.min(row[i].length, i === 4 ? 70 : 60))));
  const line = (cells) => cells.map((c, i) => (i === 4 ? c : c.padEnd(width[i]))).join("  ");
  return [line(head), line(width.map((w) => "-".repeat(w))), ...rows.map(line)].join("\n");
}

async function main() {
  let o;
  try {
    o = parse(process.argv.slice(2));
  } catch (error) {
    console.error(`maya: ${error.message}`);
    process.exit(2);
  }
  if (o.help) {
    console.log("node bin/maya.js [--scenario S5[,S6]] [--seed 42] [--hub fake|real|both] [--profile fast|full] [--json] [--matrix]");
    return;
  }
  if (o.matrix) {
    for (const row of MATRIX) console.log(`${row.status.padEnd(9)} ${row.fault} -> ${row.by}${row.note ? ` (${row.note})` : ""}`);
    return;
  }
  const chosen = o.scenarios ? SCENARIOS.filter((s) => o.scenarios.includes(s.id.toUpperCase())) : SCENARIOS;
  if (o.scenarios && chosen.length !== o.scenarios.length) {
    console.error(`maya: unknown scenario in ${o.scenarios.join(",")}; known: ${SCENARIOS.map((s) => s.id).join(", ")}`);
    process.exit(2);
  }
  const hubs = o.hub === "both" ? ["fake", "real"] : [o.hub];
  const grouped = [];
  // The hubs run side by side (each its scenarios in order), so both fit in CI's time.
  await Promise.all(hubs.map((hub) => runHub(hub)));
  // Each hub runs its scenarios in `--jobs` lanes; every scenario has its own hub and browsers.
  async function runHub(hub) {
    const items = [];
    for (const scenario of chosen) {
      const runs = scenario.runs?.(o.profile) ?? 1;
      const group = { id: scenario.id, hub, seed: o.seed, runs, results: [] };
      grouped.push(group);
      for (let run = 0; run < runs; run++) items.push({ scenario, run, runs, group });
    }
    const lane = async () => {
      for (let item = items.shift(); item; item = items.shift()) {
        const { scenario, run, runs, group } = item;
        const seed = run === 0 ? o.seed : runSeed(o.seed, scenario.id, run);
        const began = Date.now();
        const r = await runScenario(scenario, { hub, seed, profile: o.profile, run });
        r.ms = Date.now() - began;
        group.results[run] = r;
        if (!o.json) {
          const failed = r.checks.filter((c) => c.ok === false);
          process.stderr.write(`maya: ${scenario.id}${runs > 1 ? `#${run}` : ""} ${hub} ${r.status} (${r.ms} ms)\n`);
          for (const c of failed) process.stderr.write(`  red: ${c.name}: ${c.detail}\n`);
          if (failed.length) process.stderr.write(`  replay: seed=${seed} scenario=${scenario.id} hub=${hub}${run ? ` (run ${run} of seed ${o.seed})` : ""}\n`);
        }
      }
    };
    await Promise.all(Array.from({ length: o.jobs }, lane));
  }
  await awaitRecounts();
  grouped.sort((a, b) => hubs.indexOf(a.hub) - hubs.indexOf(b.hub) || chosen.findIndex((s) => s.id === a.id) - chosen.findIndex((s) => s.id === b.id));
  const results = grouped.map((g) => {
    const statuses = g.results.map((r) => r.status);
    const status = statuses.includes("red") ? "red" : statuses.every((s) => s === statuses[0]) ? statuses[0] : statuses.find((s) => s !== "ok") ?? "ok";
    const checks = g.results.flatMap((r) => r.checks);
    const okCount = checks.filter((c) => c.ok === true).length;
    const redCount = checks.filter((c) => c.ok === false).length;
    const skipCount = checks.filter((c) => c.ok === null).length;
    const reds = g.results.filter((r) => r.status === "red").map((r) => `seed=${r.seed}`);
    const summary = status.startsWith("skipped") ? "" : `${okCount} ok, ${redCount} red, ${skipCount} skipped${reds.length ? ` (${reds.join(" ")})` : ""}`;
    return { ...g, status, summary };
  });
  if (o.json) {
    console.log(JSON.stringify({ seed: o.seed, profile: o.profile, results: results.map((g) => ({ id: g.id, hub: g.hub, status: g.status, runs: g.results })) }, null, 1));
  } else {
    console.log(table(results));
    const emulated = results.flatMap((g) => g.results.flatMap((r) => r.emulated.map((e) => `${r.id} (${r.hub}): ${e}`)));
    if (emulated.length) console.log(`\nemulated (needs a real-browser run too):\n${[...new Set(emulated)].map((e) => `  - ${e}`).join("\n")}`);
    const skips = results.flatMap((g) => g.results.flatMap((r) => r.checks.filter((c) => c.ok === null).map((c) => `${r.id} (${r.hub}): ${c.name}: ${c.skipped}`)));
    if (skips.length) console.log(`\nskipped checks:\n${[...new Set(skips)].map((e) => `  - ${e}`).join("\n")}`);
  }
  const red = results.some((g) => g.status === "red");
  process.exit(red ? 1 : 0);
}

main().catch((error) => {
  console.error(`maya: ${error?.stack ?? error}`);
  process.exit(1);
});
