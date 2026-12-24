/**
 * The whole lab in headless Chromium: prepared audio through Ison, the local model, the engine and the placer, into
 * the form; typed hearings that differ and become a question; and a record of every network request, to prove that
 * none of them carries sound.
 */
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openLab, serveSite, shotsDir } from "./helpers.mjs";
import { clips, models, runtime } from "../src/hearing/sources.js";

let server;
before(async () => {
  server = await serveSite();
  mkdirSync(shotsDir, { recursive: true });
});
after(() => server.close());

const shot = (page, name) => page.screenshot({ path: join(shotsDir, `${name}.png`), fullPage: true });

/** The publishers' files the page may fetch: exactly the pinned ones. */
const pinned = new Set([
  ...Object.values(runtime).map((file) => file.url),
  ...Object.values(models).flatMap((model) => Object.values(model.files).map((file) => file.url)),
  ...clips.map((clip) => clip.url),
]);

/** Paths of the page's own files. */
const OWN = /^\/(|index\.html|main\.js|styles\.css|hearing-worker\.js|sources\.js|favicon\.ico|(fonts|assets|pkg|ison|docs)\/[\w./-]+)$/;

/** Every request is a GET of the page's own files or of a pinned file, with no body and no query. */
function assertNoSoundLeaves(requests, origin) {
  assert.ok(requests.length > 0, "requests were recorded");
  for (const request of requests) {
    const where = `${request.method} ${request.url}`;
    if (request.url.startsWith("data:") || request.url.startsWith("blob:")) continue;
    assert.equal(request.method, "GET", where);
    assert.equal(request.body, 0, `${where} carries a body`);
    const url = new URL(request.url);
    assert.equal(url.search, "", `${where} carries a query`);
    if (url.origin === origin) assert.match(url.pathname, OWN, `${where} is not one of the page's files`);
    else assert.ok(pinned.has(request.url), `${where} is not a pinned publisher's file`);
  }
}

async function choose(page, name, value) {
  await page.locator(`input[name="${name}"][value="${value}"]`).check({ force: true });
}

/** On a failure, says what the page showed: its problems, its status line and the engine's roll. */
async function diagnose(lab, name, error) {
  const status = await lab.page.locator("#status").innerText().catch(() => "?");
  const log = await lab.page.locator("#log").innerText().catch(() => "?");
  const slips = await lab.page.locator("#slips").innerText().catch(() => "?");
  console.log(`--- ${name} failed: ${error.message}\nproblems: ${JSON.stringify(lab.problems)}\nstatus: ${status}`);
  console.log(`slips:\n${slips}\nlog:\n${log.split("\n").slice(-80).join("\n")}`);
  await shot(lab.page, `failed-${name}`).catch(() => undefined);
  throw error;
}

const slipsIn = (page, field) => page.locator(`.field[data-field="${field}"] .slip`);

test("a prepared clip, through Ison and the local model, reaches the form", { timeout: 420_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await choose(page, "layout", "meeting");
    await choose(page, "source", "clips");
    await page.selectOption("#clip", "thoughts");
    await page.locator("#audible").uncheck();
    // The cursor in "notes": words with no heading go there, to be confirmed.
    await page.locator('.field[data-field="notes"]').click();
    await page.locator("#go").click();
    await page.locator('.model[data-model="zipformer"][data-state="ready"]').waitFor({ timeout: 300_000 });
    await page.locator("#slips li").first().waitFor({ timeout: 120_000 });
    await slipsIn(page, "notes").first().waitFor({ timeout: 60_000 });
    const heard = (await page.locator("#slips").innerText()).toLowerCase();
    assert.match(heard, /thoughts/);
    assert.match(heard, /apprehension/);
    const placed = (await slipsIn(page, "notes").allInnerTexts()).join(" ").toLowerCase();
    assert.match(placed, /hope/);
    assert.equal(await page.locator('.field[data-field="notes"] .slip[data-certainty="toConfirm"]').count() > 0, true);
    await page.locator("#stop").click();
    await page.locator("#log li", { hasText: "finished" }).waitFor({ timeout: 60_000 });
    await shot(page, "clip-meeting");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
  } catch (error) {
    await diagnose(lab, "clip", error);
  } finally {
    await lab.close();
  }
});

test("typed hearings that differ in a side become a question; the answer settles it", { timeout: 120_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await choose(page, "layout", "inspection");
    await choose(page, "source", "typed");
    const hear = async (first, second) => {
      await page.fill("#typed-first", first);
      await page.fill("#typed-second", second);
      await page.locator("#typed-say").click();
    };
    await hear("location north stair", "location north stair");
    await slipsIn(page, "location").first().waitFor();
    await hear("side left", "side right");
    const question = page.locator(".question").first();
    await question.waitFor();
    assert.match(await question.innerText(), /left/);
    assert.match(await question.innerText(), /right/);
    await hear("defects no crack seen", "defects no crack seen");
    await slipsIn(page, "defects").first().waitFor();
    await shot(page, "typed-question");
    await question.getByRole("button", { name: "right", exact: true }).click();
    await page.locator(".question").waitFor({ state: "detached" });
    await page.waitForFunction(() =>
      document.querySelector('.field[data-field="side"] .slip')?.textContent.includes("right"),
    );
    assert.match(await slipsIn(page, "defects").first().innerText(), /no crack seen/);
    // The headings are instructions: shown as such and counted, never written in a field, none dropped.
    assert.match(await page.locator("#unplaced .instructions").innerText(), /location/);
    // A phrase models invent over silence is refused from both hearings; the part is reported, not lost.
    await page.fill("#typed-first", "thank you");
    await page.fill("#typed-second", "thank you");
    await page.locator("#typed-say").click();
    await page.locator("#slips li.refusal", { hasText: "invent over silence" }).first().waitFor();
    await page.locator("#slips li", { hasText: "not heard: allFailed" }).waitFor();
    await page.locator("#stop").click();
    await page.locator("#log li", { hasText: "finished" }).waitFor();
    await shot(page, "typed-answered");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
  } catch (error) {
    await diagnose(lab, "typed", error);
  } finally {
    await lab.close();
  }
});

test("the order form takes rows; numbers and units are written by the engine's rules", { timeout: 120_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await choose(page, "layout", "order");
    await choose(page, "source", "typed");
    for (const said of ["item fire door quantity four size twenty five millimetres side left", "item hinge quantity twelve"]) {
      await page.fill("#typed-first", said);
      await page.fill("#typed-second", said);
      await page.locator("#typed-say").click();
      await page.waitForTimeout(700);
    }
    await page.waitForFunction(() => document.querySelector('.field[data-field="item"][data-row="2"] .slip'));
    const cell = (field, row) => page.locator(`.field[data-field="${field}"][data-row="${row}"] .slip`).first();
    assert.match(await cell("item", 1).innerText(), /fire door/);
    assert.match(await cell("quantity", 1).innerText(), /^4\b/);
    assert.match(await cell("size", 1).innerText(), /^25 mm\b/);
    assert.match(await cell("size", 1).innerText(), /heard: twenty five, millimetres/);
    assert.match(await cell("hinge-side", 1).innerText(), /left/);
    assert.match(await cell("item", 2).innerText(), /hinge/);
    assert.match(await cell("quantity", 2).innerText(), /^12\b/);
    await shot(page, "typed-order");
    assert.deepEqual(lab.problems, []);
  } catch (error) {
    await diagnose(lab, "order", error);
  } finally {
    await lab.close();
  }
});

test("a microphone's sound is captured and heard, and no request carries it", { timeout: 300_000 }, async () => {
  const lab = await openLab(server.origin, "/", { fakeMicrophone: true });
  const { page } = lab;
  try {
    await choose(page, "source", "microphone");
    await page.locator("#go").click();
    await page.locator('body[data-state="listening"]').waitFor({ timeout: 300_000 });
    await page.waitForTimeout(6_000);
    await page.locator("#stop").click();
    await page.locator("#log li", { hasText: "finished" }).waitFor({ timeout: 90_000 });
    await shot(page, "microphone");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
    assert.ok(lab.requests.some((request) => request.url === models.zipformer.files["encoder.onnx"].url));
  } catch (error) {
    await diagnose(lab, "microphone", error);
  } finally {
    await lab.close();
  }
});

test("a second hearing by Moonshine: each part is heard twice and compared", { timeout: 600_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await choose(page, "layout", "inspection");
    await choose(page, "source", "clips");
    await choose(page, "second", "moonshine");
    await page.selectOption("#clip", "portrait");
    await page.locator("#audible").uncheck();
    await page.locator("#go").click();
    await page.locator('.model[data-model="moonshine"][data-state="ready"]').waitFor({ timeout: 480_000 });
    await page.locator("#log li", { hasText: "(second hearing)" }).first().waitFor({ timeout: 90_000 });
    await page.locator("#slips li:not(.other)").first().waitFor({ timeout: 90_000 });
    await page.locator("#stop").click();
    await page.locator("#log li", { hasText: "finished" }).waitFor({ timeout: 120_000 });
    const log = await page.locator("#log").innerText();
    assert.doesNotMatch(log, /unchecked/, "every phrase was heard twice");
    await shot(page, "moonshine-second");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
  } catch (error) {
    await diagnose(lab, "moonshine", error);
  } finally {
    await lab.close();
  }
});

test("a spoken correction fixes the side, and the form says when it is ready to sign", { timeout: 120_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await choose(page, "layout", "inspection");
    await choose(page, "source", "typed");
    const hear = async (text) => {
      await page.fill("#typed-first", text);
      await page.fill("#typed-second", text);
      await page.locator("#typed-say").click();
    };
    await hear("side left");
    await page.waitForFunction(() => document.querySelector('.field[data-field="side"] .slip')?.textContent.includes("left"));
    await hear("no right");
    await page.waitForFunction(() => document.querySelector('.field[data-field="side"] .slip')?.textContent.includes("right"));
    assert.doesNotMatch(await page.locator('.field[data-field="side"]').innerText(), /\bleft\b/);
    await page.locator("#history-box summary").click();
    await page.locator("#history li", { hasText: "You corrected “left” to “right”" }).waitFor();
    await page.locator("#sign-state[data-ready]").waitFor();
    await shot(page, "spoken-correction");
  } finally {
    await lab.close();
  }
});
