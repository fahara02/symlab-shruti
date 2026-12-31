// The host page of the fixture. It imports both packages as an app would, with no worker or
// worklet URL given, so the bundler's defaults are what loads. It writes what happened into
// `globalThis.fixture` for the runner. `?worker=dedicated` takes SharedWorker away first, as on
// Chrome for Android; `?control` makes one deliberate violation, to show the counting works.

import { openShrutiBrowser } from "@fhr-den/symlab-shruti-browser";
import { prepareCapture, startCapture } from "@fhr-den/symlab-ison";

const params = new URLSearchParams(location.search);
const mode = params.has("control") ? "control" : (params.get("worker") ?? "shared");
const report = { mode, sharedWorker: false, steps: {}, violations: [], error: null, done: false };
globalThis.fixture = report;
addEventListener("securitypolicyviolation", (event) => {
  report.violations.push({ directive: event.effectiveDirective, blocked: event.blockedURI, source: event.sourceFile });
});

if (mode === "dedicated") delete globalThis.SharedWorker;
report.sharedWorker = typeof SharedWorker === "function";

const POLICY = { minPartMs: 4000, breathMs: 650, longPauseMs: 1000, softMaxMs: 6500, hardMaxMs: 8000 };
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Waits until `ready()` is true, for at most `ms`; says whether it came. */
async function until(ready, ms) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await ready()) return true;
    await sleep(100);
  }
  return false;
}

/** Ison alone: its worklet and worker load from the bundle, and frames reach the page. */
async function isonAlone(track) {
  const prepared = prepareCapture();
  await prepared.ready;
  report.steps.isonLoaded = true;
  let frames = 0;
  const capture = await prepared.start(track, {
    onEvent(event) {
      if (event.type === "frame") frames += 1;
    },
  });
  await until(() => frames >= 50, 10_000);
  await capture.stop();
  report.steps.isonFrames = frames;
}

/** shruti-browser: its worker (shared or dedicated) starts, takes Ison's sink and sends parts. */
async function shrutiSpeaks(track) {
  const shruti = await openShrutiBrowser({ url: location.origin, transport: "ws", journal: { owner: "csp-fixture" }, cutting: POLICY });
  report.steps.workerStarted = true;
  const dictation = await shruti.open("inspection", "speaker");
  let levels = 0;
  const states = [];
  const messages = [];
  dictation.onLevel(() => (levels += 1));
  dictation.onState((state) => states.push(state.kind));
  dictation.onMessage((message) => messages.push(message.kind === "event" ? message.event.kind : message.kind));
  const { port1, port2 } = new MessageChannel();
  const capture = await startCapture(track, { sink: port1 });
  await dictation.speak(port2, { stop: () => capture.stop() });
  await until(async () => levels > 0 && (await shruti.stats()).partsSent >= 1 && messages.includes("phrase"), 30_000);
  Object.assign(report.steps, { levels, states: [...new Set(states)], messages: [...new Set(messages)], stats: await shruti.stats() });
  await dictation.stopSpeaking();
  await shruti.close();
}

async function run() {
  if (mode === "control") {
    // A chunk of its own, so the build's scan for blob: workers can leave it out.
    const { control } = await import("./control.js");
    report.steps.control = control();
    return sleep(500);
  }
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const [track] = stream.getAudioTracks();
  await isonAlone(track);
  await shrutiSpeaks(track);
  track.stop();
}

run()
  .catch((error) => {
    report.error = `${error?.name}: ${error?.code ?? ""} ${error?.message}`;
  })
  .finally(() => {
    report.done = true;
  });
