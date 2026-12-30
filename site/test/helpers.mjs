/**
 * Shared by the lab's browser tests: a static server for _site/, a headless Chromium, a record of every request the
 * page makes, and a local copy of the publishers' files so that repeated runs do not download them again.
 * The copy is served through Playwright's routing, so every request still appears in the record.
 */
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const site = join(here, "..", "_site");
const fetchedDir = process.env.SHRUTI_LAB_CACHE ?? join(here, "..", "..", "target", "site-test", "fetched");
export const shotsDir = process.env.SHRUTI_LAB_SHOTS ?? join(here, "..", "..", "target", "site-test", "shots");

const require = createRequire(join(process.env.NODE_PATH ?? join(here, ".."), "noop.js"));
const { chromium } = require("playwright");

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".map": "application/json",
  ".wasm": "application/wasm",
  ".woff2": "font/woff2",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".mp3": "audio/mpeg",
};

/** Serves _site/ on a free port. */
export async function serveSite() {
  const server = createServer(async (request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname)).replace(/^([\\/])+/, "");
    if (path === "blank") {
      // A page of the site's origin with nothing on it, for tests of single modules.
      response.writeHead(200, { "content-type": TYPES[".html"] }).end("<!doctype html><title>blank</title>");
      return;
    }
    const file = join(site, path === "" ? "index.html" : path);
    if (!file.startsWith(site) || !existsSync(file)) {
      response.writeHead(404).end();
      return;
    }
    try {
      const body = await readFile(file);
      response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
      response.end(body);
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  return { origin: `http://127.0.0.1:${port}`, close: () => new Promise((resolve) => server.close(resolve)) };
}

const keyOf = (url) => createHash("sha256").update(url).digest("hex");

/** Answers a publisher's file from the local copy, fetching it once. */
async function fromCopy(route) {
  const url = route.request().url();
  mkdirSync(fetchedDir, { recursive: true });
  const file = join(fetchedDir, keyOf(url));
  if (!existsSync(file)) {
    const response = await fetch(url);
    if (!response.ok) {
      await route.fulfill({ status: response.status, body: "" });
      return;
    }
    await writeFile(file, Buffer.from(await response.arrayBuffer()));
  }
  await route.fulfill({
    status: 200,
    headers: { "access-control-allow-origin": "*", "content-type": "application/octet-stream" },
    body: await readFile(file),
  });
}

/**
 * A page of the lab in a fresh headless Chromium, with every request, console message and page error recorded.
 * @returns {Promise<{page, requests, problems, close}>}
 */
export async function openLab(
  origin,
  path = "/",
  { fakeMicrophone = false, audioFile, denyMicrophone = false, viewport = { width: 1280, height: 1000 }, autoplay = true } = {},
) {
  const args = [];
  if (autoplay) args.push("--autoplay-policy=no-user-gesture-required");
  // The browser's question about the microphone: answered yes, or refused, without a person.
  args.push(denyMicrophone ? "--deny-permission-prompts" : "--use-fake-ui-for-media-stream");
  // Chromium's own fake microphone: a beep every second, or the sound of a WAV file, played in a loop.
  if (fakeMicrophone) args.push("--use-fake-device-for-media-stream");
  if (audioFile) args.push(`--use-file-for-fake-audio-capture=${audioFile}`);
  const browser = await chromium.launch({ args });
  const context = await browser.newContext({ viewport, deviceScaleFactor: 1 });
  if (fakeMicrophone) await context.grantPermissions(["microphone"]);
  const page = await context.newPage();
  const requests = [];
  const problems = [];
  const record = (request) =>
    requests.push({
      url: request.url(),
      method: request.method(),
      body: request.postDataBuffer()?.byteLength ?? 0,
      kind: request.resourceType(),
    });
  context.on("request", record);
  page.on("console", (message) => {
    if (message.type() === "error") problems.push(`console: ${message.text()}`);
  });
  page.on("pageerror", (error) => problems.push(`page: ${error.message}`));
  page.on("websocket", (socket) => problems.push(`websocket: ${socket.url()}`));
  await context.route("https://huggingface.co/**", fromCopy);
  await page.goto(`${origin}${path}`);
  return { page, requests, problems, close: () => browser.close() };
}

/** A 16 kHz mono 16-bit WAV file of these samples, for Chromium's fake microphone. */
export function wavBytes(samples, rate = 16_000) {
  const data = Buffer.alloc(samples.length * 2);
  samples.forEach((value, index) => data.writeInt16LE(Math.max(-32768, Math.min(32767, value)), index * 2));
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate * 2, 28);
  head.writeUInt16LE(2, 32);
  head.writeUInt16LE(16, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}
