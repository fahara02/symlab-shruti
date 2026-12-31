import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { runScenario, recounts } from "../src/run.js";
import { SCENARIOS, MATRIX } from "../src/scenarios/index.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const bin = path.join(here, "../bin/maya.js");
const root = path.join(here, "../../..");

/** A small scenario: one tab speaks a few seconds; `lose` makes the fake hub lose taken sound. */
function tiny(lose) {
  return {
    id: "T1",
    name: "tiny",
    async run(ctx) {
      const browser = await ctx.browser();
      const tab = await browser.openTab("A");
      const log = await tab.open(ctx.profileName, "speaker");
      if (lose) {
        // The fake hub loses sound it said it took: the last frame of the first part is gone
        // when its cut comes. (A dropped cut is no loss: the hub cuts the part at what arrived.)
        const command = ctx.hub.command.bind(ctx.hub);
        let dropped = false;
        ctx.hub.command = (socket, ask, c) => {
          if (c.kind === "cut" && !dropped) {
            const frames = ctx.hub.dictations.get(socket.session.dictationId).sound.get(c.part);
            if (frames && frames.length > 1) {
              dropped = true;
              frames.pop();
            }
          }
          return command(socket, ask, c);
        };
      }
      const sound = ctx.speech([{ kind: "pause", ms: 300 }, { kind: "speech", ms: 2_000 }, { kind: "pause", ms: 1_200 }, { kind: "speech", ms: 2_000 }, { kind: "pause", ms: 1_000 }]);
      const capture = await tab.speak(log, sound.samples, { speed: 4 });
      // The sound runs out (no stop by the clock): the same seed gives the same parts.
      await ctx.until(() => !capture.live, 10_000, 20);
      ctx.settleMs = 3_000;
    },
  };
}

// covers: REQ-MAYA-001, REQ-MAYA-002, REQ-MAYA-005
test("a run is green when nothing is lost, red when a part is lost, and the same seed runs again the same way", async () => {
  const green = await runScenario(tiny(false), { hub: "fake", seed: 11 });
  assert.equal(green.status, "ok", JSON.stringify(green.checks.filter((c) => c.ok === false)));
  const red = await runScenario(tiny(true), { hub: "fake", seed: 11 });
  assert.equal(red.status, "red");
  assert.ok(red.checks.some((c) => c.ok === false && c.name === "zero loss (sample accounting)"));
  // The seed fixes the sound and the recogniser's draws: the same parts, the same levels.
  const again = await runScenario(tiny(false), { hub: "fake", seed: 11 });
  const loss = (r) => r.checks.find((c) => c.name === "zero loss (sample accounting)").detail;
  assert.match(loss(green), /heard \d+/);
  assert.equal(loss(again), loss(green));
  const other = await runScenario(tiny(false), { hub: "fake", seed: 12 });
  assert.notEqual(loss(other), loss(green));
  // A scenario for the real hub only is skipped on the fake one, with its reason, never ok.
  const s9 = SCENARIOS.find((s) => s.id === "S9");
  const skipped = await runScenario(s9, { hub: "fake", seed: 1 });
  assert.match(skipped.status, /^skipped\(/);
});

// covers: REQ-MAYA-001
test("the command line refuses bad arguments, lists the matrix and knows every scenario", () => {
  const bad = spawnSync(process.execPath, [bin, "--hub", "nowhere"], { encoding: "utf8" });
  assert.equal(bad.status, 2);
  const unknown = spawnSync(process.execPath, [bin, "--scenario", "S99"], { encoding: "utf8" });
  assert.equal(unknown.status, 2);
  const matrix = spawnSync(process.execPath, [bin, "--matrix"], { encoding: "utf8" });
  assert.equal(matrix.status, 0);
  assert.equal(matrix.stdout.trim().split("\n").length, MATRIX.length);
  const ids = SCENARIOS.map((s) => s.id);
  for (const id of ["S1", "S2", "S3", "S4", "S4h", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "S12", "S13", "S14", "S15", "S16"]) assert.ok(ids.includes(id), id);
  assert.equal(MATRIX.length, 15, "every row of the fault matrix is listed");
});

// covers: REQ-MAYA-008
test("CI runs the suite on both hubs and a release cannot publish before it passes", () => {
  const ci = readFileSync(path.join(root, ".github/workflows/ci.yml"), "utf8");
  const release = readFileSync(path.join(root, ".github/workflows/release.yml"), "utf8");
  for (const text of [ci, release]) {
    assert.match(text, /node npm\/shruti-maya\/bin\/maya\.js --hub both --profile fast/);
    assert.match(text, /cargo build[^\n]*shruti-server/);
  }
  // In the release, the publishing jobs need the check that runs Maya.
  const maya = release.slice(release.indexOf("maya:"));
  assert.ok(release.includes("maya:"), "a maya job in the release");
  for (const job of ["crates:", "npm:", "node-addon:"]) {
    const at = release.indexOf(`\n  ${job}`);
    assert.ok(at > 0, job);
    const block = release.slice(at, at + 400);
    assert.match(block, /needs: \[?[^\n]*maya/, `${job} needs maya`);
  }
  assert.ok(maya.length > 0);
});

// covers: REQ-MAYA-009
test("S16 drains the fake hub with goAway, starts it again and resumes within P13, nothing lost or twice", async () => {
  const s16 = SCENARIOS.find((s) => s.id === "S16");
  const result = await runScenario(s16, { hub: "fake", seed: 1 });
  // The later recount of orphan rows is not waited for here: its browser and hub close now.
  for (const recount of recounts.splice(0)) await recount.close();
  const red = result.checks.filter((c) => c.ok === false);
  assert.equal(result.status, "ok", JSON.stringify(red));
  const p13 = result.checks.find((c) => c.name.startsWith("P13"));
  assert.ok(p13?.ok, JSON.stringify(p13));
  for (const name of ["zero loss (sample accounting)", "zero duplicates"]) assert.ok(result.checks.some((c) => c.name === name && c.ok === true), name);
});

// covers: REQ-MAYA-012
test("S8 on the fake hub: a crashed tab and a tab frozen with its locks held both show speakerGone within 0.5 s", async () => {
  const s8 = SCENARIOS.find((s) => s.id === "S8");
  const result = await runScenario(s8, { hub: "fake", seed: 3 });
  for (const recount of recounts.splice(0)) await recount.close();
  const red = result.checks.filter((c) => c.ok === false);
  assert.deepEqual(red, []);
  assert.ok(["ok", "emulated"].includes(result.status), result.status);
  const frozen = result.checks.find((c) => c.name.startsWith("frozen with its locks held"));
  assert.ok(frozen?.ok, JSON.stringify(frozen));
});

// covers: REQ-ISON-007
test("S17, S18 and S19 account for Ison's marks on the fake hub: cut at the mark, the next part right, a gap missing", async () => {
  for (const id of ["S17", "S18", "S19"]) {
    const scenario = SCENARIOS.find((s) => s.id === id);
    const result = await runScenario(scenario, { hub: "fake", seed: 5 });
    for (const recount of recounts.splice(0)) await recount.close();
    const red = result.checks.filter((c) => c.ok === false);
    assert.equal(result.status, "ok", `${id}: ${JSON.stringify(red)}`);
    for (const name of ["the open part ends at the mark's exact sample", "the next part's command says its segment", "the hub's event for the next part says its segment"]) {
      assert.ok(result.checks.some((c) => c.name === name && c.ok === true), `${id}: ${name}`);
    }
  }
  const s19 = await runScenario(SCENARIOS.find((s) => s.id === "S19"), { hub: "fake", seed: 6 });
  for (const recount of recounts.splice(0)) await recount.close();
  assert.ok(s19.checks.some((c) => c.name === "the gap is reported missing, with where it ends" && c.ok === true));
  assert.ok(s19.checks.some((c) => c.name === "sample accounting (loss only where reported)" && c.ok === true));
});

// covers: REQ-SPEAKERS-012, REQ-SPEAKERS-011
test("S21 on the fake hub: every phrase has its speakers after it, labels win, nothing waits", async () => {
  const s21 = SCENARIOS.find((s) => s.id === "S21");
  const result = await runScenario(s21, { hub: "fake", seed: 2 });
  for (const recount of recounts.splice(0)) await recount.close();
  const red = result.checks.filter((c) => c.ok === false);
  assert.equal(result.status, "ok", JSON.stringify(red));
  for (const prefix of ["every phrase has its speakers", "speakers reach the page", "a part's speakers come after", "a label is one speaker", "no phrase waits", "a viewer attaching later"]) {
    assert.ok(result.checks.some((c) => c.name.startsWith(prefix) && c.ok === true), prefix);
  }
});
