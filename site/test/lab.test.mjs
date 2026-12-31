/**
 * The whole lab in headless Chromium: a synthesized voice through the fake microphone, Ison, the local model, the
 * engine and the placer, onto the card; the synthesized samples; typing; a refused microphone; a second hearing; and
 * a record of every network request, to prove that none of them carries sound.
 */
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openLab, serveSite, shotsDir, wavBytes } from "./helpers.mjs";
import { models, runtime } from "../src/hearing/sources.js";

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
]);

/** Paths of the page's own files. */
const OWN = /^\/(|index\.html|main\.js|styles\.css|hearing-worker\.js|sources\.js|favicon\.ico|(fonts|assets|pkg|ison|docs|samples)\/[\w./-]+)$/;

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

/** On a failure, says what the page showed: its problems, its status line, the card and the engine's roll. */
async function diagnose(lab, name, error) {
  const read = (selector) => lab.page.locator(selector).innerText().catch(() => "?");
  console.log(`--- ${name} failed: ${error.message}\nproblems: ${JSON.stringify(lab.problems)}`);
  console.log(`status: ${await read("#status")}\ncard: ${await read("#card")}\nslips:\n${await read("#slips")}`);
  console.log(`log:\n${(await read("#log")).split("\n").slice(-60).join("\n")}`);
  const capture = await lab.page
    .evaluate(() => {
      const desk = window.shrutiLab?.desk;
      const room = desk?.segmenter;
      return JSON.stringify({
        frames: desk?.frames,
        ready: desk?.ready,
        capture: Boolean(desk?.capture),
        troubles: desk?.troubles,
        floor: room?.floor,
        loudest: room ? Math.max(0, ...room.recent) : null,
        parts: desk?.assigned?.size,
      });
    })
    .catch((failure) => String(failure));
  console.log(`capture: ${capture}`);
  await shot(lab.page, `failed-${name}`).catch(() => undefined);
  throw error;
}

const line = (page, field) => page.locator(`#${field}-body .words`);
const lineText = async (page, field) => (await line(page, field).allInnerTexts()).join(" ").toLowerCase();
const waitForLine = (page, field, pattern, timeout = 120_000) =>
  page.waitForFunction(
    ([id, source]) => new RegExp(source, "i").test([...document.querySelectorAll(`#${id}-body .words`)].map((node) => node.textContent).join(" ")),
    [field, pattern.source],
    { timeout },
  );

/** The sample as 16 kHz samples, decoded by the browser, with quiet before and after it. */
async function voiceFile(name, { leadSeconds, tailSeconds }) {
  const lab = await openLab(server.origin, "/blank");
  try {
    const samples = await lab.page.evaluate(async (url) => {
      const bytes = await (await fetch(url)).arrayBuffer();
      const audio = await new OfflineAudioContext(1, 16_000 * 30, 16_000).decodeAudioData(bytes);
      return Array.from(audio.getChannelData(0), (value) => Math.round(value * 32767));
    }, `/samples/${name}.mp3`);
    const quiet = (seconds) => new Array(Math.round(seconds * 16_000)).fill(0);
    const file = join(shotsDir, `voice-${name}.wav`);
    writeFileSync(file, wavBytes([...quiet(leadSeconds), ...samples, ...quiet(tailSeconds)]));
    return file;
  } finally {
    await lab.close();
  }
}

test("the first screen is the card and one button", { timeout: 60_000 }, async () => {
  for (const [name, viewport] of [["first-screen", { width: 1280, height: 900 }], ["first-screen-phone", { width: 390, height: 844 }]]) {
    const lab = await openLab(server.origin, "/", { viewport });
    try {
      const { page } = lab;
      await page.locator("#card").waitFor();
      const visibleButtons = await page.locator("main button:visible").count();
      assert.equal(visibleButtons, 1, "one button on the first screen");
      assert.equal(await page.locator("main input[type=radio]:visible").count(), 0, "no pickers on the first screen");
      assert.match(await page.locator("#name-body").innerText(), /say your name/i);
      assert.match(await page.locator(".private").innerText(), /stays in this browser/);
      await page.waitForTimeout(900);
      await shot(page, name);
      assert.deepEqual(lab.problems, []);
    } finally {
      await lab.close();
    }
  }
});

test("a synthesized voice on the microphone writes the name and the wish on the card", { timeout: 420_000 }, async () => {
  // Chromium plays the file as the microphone, in a loop: quiet first, so the model is ready before the voice.
  const audioFile = await voiceFile("anna", { leadSeconds: 12, tailSeconds: 10 });
  const lab = await openLab(server.origin, "/", { fakeMicrophone: true, audioFile, autoplay: false });
  const { page } = lab;
  try {
    await page.locator("#go").click();
    await page.locator('body[data-state="listening"]').waitFor({ timeout: 300_000 });
    // What the model makes of a synthesized name varies ("anna", "enna"); where the page puts each part does not.
    await waitForLine(page, "name", /\w/);
    await waitForLine(page, "wish", /people/);
    await page.locator("#go").click();
    await page.locator('body[data-state="done"]').waitFor({ timeout: 60_000 });
    const name = await lineText(page, "name");
    const wish = await lineText(page, "wish");
    assert.match(name, /^\S+$/, `the name is the one word after "my name is": ${name}`);
    assert.match(wish, /more time for the people i love/, `the wish is on the wish line: ${wish}`);
    assert.doesNotMatch(wish, new RegExp(`\\b${name}\\b`), "the name is not on the wish line");
    assert.doesNotMatch(name, /people|love|wish/, "no word of the wish is on the name line");
    assert.match(await page.locator("#heard-as").innerText(), /my name is/i);
    assert.equal(await page.locator("#loose").isHidden(), true, "every word is on a line or among the directions");
    await page.waitForTimeout(1_600);
    await shot(page, "microphone-card");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
    assert.ok(lab.requests.some((request) => request.url === models.zipformer.files["encoder.onnx"].url));
  } catch (error) {
    await diagnose(lab, "microphone", error);
  } finally {
    await lab.close();
  }
});

test("a refused microphone says so plainly and offers typing and the samples", { timeout: 120_000 }, async () => {
  const lab = await openLab(server.origin, "/", { denyMicrophone: true, autoplay: false });
  const { page } = lab;
  try {
    await page.locator("#go").click();
    await page.locator("#fallback:not([hidden])").waitFor({ timeout: 30_000 });
    assert.match(await page.locator("#trouble-title").innerText(), /microphone/i);
    assert.match(await page.locator("#trouble-text").innerText(), /type|sample/i);
    assert.equal(await page.locator('body[data-state="idle"]').count(), 1);
    await shot(page, "microphone-refused");
    // Typing, in the same card, through the same engine.
    await page.locator("#type-it").click();
    await page.fill("#type-name", "Noor");
    await page.fill("#type-wish", "a year of small kind surprises");
    await page.locator("#go").click();
    await page.locator('body[data-state="done"]').waitFor({ timeout: 30_000 });
    assert.equal(await lineText(page, "name"), "noor");
    assert.equal(await lineText(page, "wish"), "a year of small kind surprises");
    await page.waitForTimeout(1_600);
    await shot(page, "typed-card");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
  } catch (error) {
    await diagnose(lab, "refused", error);
  } finally {
    await lab.close();
  }
});

test("the synthesized sample of Tom: a name, then a wish that starts with “I wish” and keeps it", { timeout: 420_000 }, async () => {
  const lab = await openLab(server.origin, "/", { autoplay: false });
  const { page } = lab;
  try {
    await page.locator("#more > summary").click();
    await page.locator('.drawer .sample[data-sample="tom"]').click();
    await page.locator('body[data-state="done"]').waitFor({ timeout: 300_000 });
    assert.match(await lineText(page, "name"), /^tom$/);
    assert.match(await lineText(page, "wish"), /walks/);
    assert.match(await lineText(page, "wish"), /^i wish/);
    assert.match(await page.locator("#heard-as").innerText(), /my name is/i);
    assert.match(await page.locator("#slips").innerText(), /tom/i);
    await shot(page, "sample-tom");
    assert.deepEqual(lab.problems, []);
    assertNoSoundLeaves(lab.requests, server.origin);
  } catch (error) {
    await diagnose(lab, "sample", error);
  } finally {
    await lab.close();
  }
});

test("a second hearing by Moonshine: each part is heard twice and compared", { timeout: 600_000 }, async () => {
  const lab = await openLab(server.origin);
  const { page } = lab;
  try {
    await page.locator("#more > summary").click();
    await page.locator('input[name="second"][value="moonshine"]').check({ force: true });
    await page.locator('.drawer .sample[data-sample="anna"]').click();
    await page.locator('.model[data-model="moonshine"][data-state="ready"]').waitFor({ timeout: 480_000 });
    await page.locator("#log li", { hasText: "(second hearing)" }).first().waitFor({ timeout: 90_000 });
    await page.locator('body[data-state="done"]').waitFor({ timeout: 120_000 });
    // A question, if the two hearings differ in a word that matters, is shown under the card.
    const questions = await page.locator("#questions .question").count();
    if (questions === 0) assert.match(await lineText(page, "name"), /anna/);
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
