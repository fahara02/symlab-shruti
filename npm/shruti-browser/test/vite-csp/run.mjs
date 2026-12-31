// The Vite production test: packs shruti-client and shruti-browser as npm would publish them,
// installs them with Ison into a fresh copy of this fixture, runs `vite build` (no config: the
// defaults are what is tested), serves the build under the strict policy in server.mjs with a demo
// hub behind it, and opens it in headless Chromium with a fake microphone: once with a shared
// worker, once with SharedWorker taken away (the dedicated worker), and once as a control that
// breaks the policy on purpose. Resolves with what each page reported.
//
//   SHRUTI_SERVER=<shruti-server> [ISON_PACKAGE=<tarball or folder>] node run.mjs
//
// ISON_PACKAGE defaults to npm's `next` Ison. Needs the network for npm and Playwright's Chromium
// (installed with its system libraries unless VITE_CSP_NO_INSTALL is set).

import { spawn, execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { serve } from "./server.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const browserPackage = resolve(here, "../..");
const clientPackage = resolve(here, "../../../shruti-client");
const FLAGS = ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required"];

function sh(command, args, cwd) {
  return execFileSync(command, args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
}

/** A fresh app folder: this fixture's page, the two packed packages, Ison, Vite and Playwright. */
function install(work, ison) {
  const app = join(work, "app");
  cpSync(here, app, { recursive: true, filter: (path) => !/node_modules|dist|\.tgz$/.test(path.slice(here.length)) });
  const packs = join(work, "packs");
  mkdirSync(packs);
  for (const folder of [clientPackage, browserPackage]) sh("npm", ["pack", "--loglevel=error", "--pack-destination", packs], folder);
  const tarballs = readdirSync(packs).map((name) => join(packs, name));
  // The peer range `>=1.3.0` does not take a prerelease, such as a local Ison 1.4 release candidate.
  const prerelease = !/^@fhr-den\/symlab-ison@\d+\.\d+\.\d+$/.test(ison);
  sh("npm", ["install", "--no-audit", "--no-fund", "--loglevel=error", ...(prerelease ? ["--legacy-peer-deps"] : []), ...tarballs, ison], app);
  if (!process.env.VITE_CSP_NO_INSTALL) sh("node", ["node_modules/playwright/cli.js", "install", "--with-deps", "chromium"], app);
  return app;
}

async function startHub(binary) {
  const hub = spawn(binary, ["--demo", "--listen", "127.0.0.1:0"], { stdio: ["ignore", "ignore", "pipe"] });
  let text = "";
  const url = await new Promise((done, fail) => {
    hub.stderr.on("data", (chunk) => {
      text += chunk;
      const found = text.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (found) done(found[0]);
    });
    hub.on("exit", () => fail(new Error(`the hub ended: ${text}`)));
  });
  return { hub, url };
}

/** Opens one page in a fresh browser profile and gathers its report, console errors and the server's view. */
async function visit(browser, server, query) {
  const context = await browser.newContext({ permissions: ["microphone"] });
  const page = await context.newPage();
  const console = [];
  page.on("console", (message) => message.type() === "error" && console.push(message.text()));
  page.on("pageerror", (error) => console.push(`pageerror: ${error.message}`));
  await page.goto(`${server.origin}/${query}`);
  await page.waitForFunction(() => globalThis.fixture?.done === true, null, { timeout: 120_000 });
  const report = await page.evaluate(() => globalThis.fixture);
  await page.waitForTimeout(1000); // reports of the last moments arrive
  await context.close();
  const seen = server.take();
  return { ...report, consoleErrors: console, cspReports: seen.reports, requested: seen.requests };
}

/** Builds, serves and visits the fixture; resolves with the build's files and each page's report. */
export async function runFixture({ hubBinary = process.env.SHRUTI_SERVER, ison = process.env.ISON_PACKAGE ?? "@fhr-den/symlab-ison@next" } = {}) {
  const work = mkdtempSync(join(tmpdir(), "shruti-vite-csp-"));
  const app = install(work, ison);
  sh("node", ["node_modules/vite/bin/vite.js", "build", "--logLevel", "warn"], app);
  const dist = join(app, "dist");
  const assets = readdirSync(join(dist, "assets"));
  const built = assets.map((name) => ({ name, text: readFileSync(join(dist, "assets", name), "utf8") }));
  const html = readFileSync(join(dist, "index.html"), "utf8");
  const { hub, url } = await startHub(hubBinary);
  const server = await serve(dist, url);
  const { chromium } = await import(pathToFileURL(join(app, "node_modules/playwright/index.mjs")).href);
  const browser = await chromium.launch({ args: FLAGS });
  try {
    const pages = {};
    for (const [name, query] of [["control", "?control"], ["shared", ""], ["dedicated", "?worker=dedicated"]]) pages[name] = await visit(browser, server, query);
    return {
      assets,
      inlineScriptInHtml: /<script(?![^>]*\bsrc=)[^>]*>/i.test(html),
      blobOrDataWorkers: built.filter(({ name }) => !name.startsWith("control-")).filter(({ text }) => /new (?:Shared)?Worker\(\s*["'`](?:blob|data):|createObjectURL/.test(text)).map(({ name }) => name),
      sharedWorkerName: built.some(({ text }) => text.includes("symlab-shruti-v1")),
      pages,
    };
  } finally {
    await browser.close();
    await server.close();
    hub.kill();
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const result = await runFixture();
  console.log(JSON.stringify(result, null, 2));
}
