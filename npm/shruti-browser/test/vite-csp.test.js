// The real Vite production build under a strict Content-Security-Policy, in headless Chromium
// with a fake microphone (test/vite-csp/run.mjs). It needs the network, a demo hub binary and a
// browser, so it runs only when asked: SHRUTI_VITE_CSP=1 and SHRUTI_SERVER=<shruti-server>
// (ISON_PACKAGE names a local Ison build; npm's `next` otherwise).

import { test } from "node:test";
import assert from "node:assert/strict";

const asked = Boolean(process.env.SHRUTI_VITE_CSP && process.env.SHRUTI_SERVER);

/** Every way a page can show a policy violation: its event, the browser's report, its console. */
function violations(page) {
  const refused = page.consoleErrors.filter((text) => /Content Security Policy|Refused to/i.test(text));
  return { events: page.violations.length, reports: page.cspReports.length, console: refused.length };
}

// covers: REQ-BUNDLE-005
test("under vite build and a strict policy the shared worker and the dedicated worker start, Ison's worklet loads, frames flow and nothing is refused", { skip: !asked, timeout: 900_000 }, async () => {
  const { runFixture } = await import("./vite-csp/run.mjs");
  const result = await runFixture();
  console.log(JSON.stringify(result, null, 2));
  assert.equal(result.inlineScriptInHtml, false, "the built page has no inline script");
  assert.deepEqual(result.blobOrDataWorkers, [], "no blob: or data: worker in the build");
  assert.ok(result.sharedWorkerName, "the shared worker's name is in the build");

  // The control breaks the policy on purpose: the counting sees it.
  const control = result.pages.control;
  assert.ok(violations(control).events >= 1 && violations(control).reports >= 1, `the control's violation is seen: ${JSON.stringify(violations(control))}`);

  for (const [name, page] of [["shared", result.pages.shared], ["dedicated", result.pages.dedicated]]) {
    assert.equal(page.error, null, `${name}: ${page.error}`);
    assert.equal(page.sharedWorker, name === "shared", `${name}: SharedWorker present as asked`);
    assert.ok(page.steps.isonLoaded, `${name}: Ison's worklet and worker loaded`);
    assert.ok(page.steps.isonFrames >= 50, `${name}: Ison's frames reached the page (${page.steps.isonFrames})`);
    assert.ok(page.steps.workerStarted, `${name}: shruti-browser's worker started`);
    assert.ok(page.steps.levels > 0, `${name}: frames reached shruti-browser's worker`);
    assert.ok(page.steps.stats.partsSent >= 1, `${name}: a part went to the hub (${JSON.stringify(page.steps.stats)})`);
    assert.ok(page.steps.messages.includes("phrase"), `${name}: the hub heard it (${page.steps.messages})`);
    assert.deepEqual(violations(page), { events: 0, reports: 0, console: 0 }, `${name}: ${JSON.stringify([page.violations, page.cspReports, page.consoleErrors])}`);
    assert.deepEqual(page.consoleErrors, [], `${name}: no console error`);
  }
});
