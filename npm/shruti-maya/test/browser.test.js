import { test } from "node:test";
import assert from "node:assert/strict";
import { Browser } from "../src/browser.js";
import { FakeHub } from "../src/fake-hub.js";
import { script } from "../src/recogniser.js";
import { seeded } from "../src/prng.js";
import { LockManager } from "../src/locks.js";
import { DICTATION } from "../src/run.js";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

async function run() {
  const rand = seeded(9);
  const hub = new FakeHub(rand, script(rand, { latency: [1, 10] }));
  const key = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  return { hub, observe: () => {}, cutting: DICTATION, profile: "maya", key };
}

// covers: REQ-MAYA-004
test("Web Locks as the engine uses them: exclusive, ifAvailable, steal, and a dead client's locks let go", async () => {
  const locks = new LockManager();
  const a = locks.client("a");
  const b = locks.client("b");
  let releaseA;
  await new Promise((held) => a.request("x", () => new Promise((r) => { releaseA = r; held(); })));
  assert.equal(await b.request("x", { ifAvailable: true }, (lock) => lock), null);
  let bGot = false;
  const waiting = b.request("x", () => { bGot = true; });
  await wait(5);
  assert.equal(bGot, false);
  releaseA();
  await waiting;
  assert.equal(bGot, true);
  // A steal aborts the holder's request.
  const held = a.request("y", () => new Promise(() => {}));
  await wait(1);
  await b.request("y", { steal: true }, () => "stolen");
  await assert.rejects(held, (e) => e.name === "AbortError");
  // A crashed client: its lock goes to the one waiting at once.
  a.request("z", () => new Promise(() => {}));
  await wait(1);
  const next = b.request("z", () => "mine");
  locks.dropClient("a");
  assert.equal(await next, "mine");
});

// covers: REQ-MAYA-004
test("the engine's own page and worker run in emulated tabs: a crashed speaker tab is seen gone at once, the journal outlives a restart", async () => {
  const r = await run();
  const browser = await new Browser(r, { name: "t" }).start();
  try {
    const a = await browser.openTab("A");
    const v = await browser.openTab("V");
    const log = await a.open("maya", "speaker");
    const logV = await v.attach(log.handle.dictationId, "viewer");
    const samples = new Int16Array(16_000 * 3);
    for (let i = 0; i < samples.length; i++) samples[i] = Math.round(4000 * Math.sin(i / 9));
    const capture = await a.speak(log, samples, { speed: 4 });
    for (let i = 0; i < 200 && capture.emitted < 16_000; i++) await wait(10);
    // Offline from here: what the tab says now stays on the device.
    r.hub.net.cut();
    for (let i = 0; i < 200 && capture.emitted < 40_000; i++) await wait(10);
    a.crash();
    // The worker sees the crashed tab's lock go at once: its dictation's speaker is gone.
    const dictation = () => browser.shared.coordinator().dictations.get(log.handle.dictationId);
    for (let i = 0; i < 100 && !dictation().speakerGone; i++) await wait(5);
    assert.ok(dictation().speakerGone, "speakerGone in the worker");
    assert.equal(logV.handle.state().kind, "offline", "the viewer shows offline first, as the engine ranks it");
    // The sound kept while offline stays on the device through a browser restart.
    for (let i = 0; i < 100 && browser.rows().length === 0; i++) await wait(10);
    const before = browser.rows().length;
    assert.ok(before > 0);
    await browser.restart();
    assert.equal(browser.rows().length, before);
    const again = await browser.openTab("A2");
    const kept = await again.api.kept();
    assert.equal(kept[0].dictationId, log.handle.dictationId);
  } finally {
    browser.close();
    await r.hub.stop();
  }
});

// covers: REQ-MAYA-004
test("without SharedWorker each tab gets a dedicated worker shaped as the browser's: no close()", async () => {
  const r = await run();
  const browser = await new Browser(r, { name: "d", sharedWorker: false }).start();
  try {
    const a = await browser.openTab("A");
    assert.equal(browser.workers.length, 1);
    assert.equal(typeof a.scope.Worker, "function");
    assert.equal(a.scope.SharedWorker, undefined);
    const worker = new a.scope.Worker();
    assert.equal(worker.close, undefined);
    assert.equal(typeof worker.terminate, "function");
  } finally {
    browser.close();
    await r.hub.stop();
  }
});
